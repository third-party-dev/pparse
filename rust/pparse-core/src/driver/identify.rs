//! `identify` requests: what a range of a source is, by the rules a file is identified with
//! (spec/identification.md, "Inside containers"), and the fixed state of profiles.

use super::*;
use crate::probe;
use crate::scanner::{Entry, FixedChoice, Prober, Sample};

/// The most bytes read for the signatures.
const HEAD: u64 = 1 << 16;

struct RangeProber<'d, P: Plugins, S: Sources, L: Policy> {
    driver: &'d mut Driver<P, S, L>,
    range: Extent,
}

impl<P: Plugins, S: Sources, L: Policy> Prober for RangeProber<'_, P, S, L> {
    fn probe(&mut self, entry: &Entry, sample: &Sample) -> Option<bool> {
        let fixed = self.driver.entry_fixed(entry)?;
        let mut ctx = self.driver.plugins.probe_context(&entry.plugin)?;
        let driver = &mut *self.driver;
        probe::run(&mut *ctx, &mut |r| driver.read_range(r), self.range, &dec(&fixed), sample.name)
    }
}

impl<P: Plugins, S: Sources, L: Policy> Driver<P, S, L> {
    pub(super) fn table(&mut self) -> Option<Rc<Scanner>> {
        if self.scanner.is_none() {
            self.scanner = self.plugins.scanner();
        }
        self.scanner.clone()
    }

    /// What opens `range`, as (plugin, profile): empty when nothing matches, several when the rules
    /// do not decide. `name` may be a path; only its last part counts.
    pub fn identify(&mut self, name: &str, range: Extent) -> Vec<(String, Option<String>)> {
        let Some(table) = self.table() else { return Vec::new() };
        let base = name.rsplit('/').next().unwrap_or(name);
        let want = (table.sample_len() as u64).clamp(16, HEAD).min(range.length);
        let head = self.read_range(Extent { length: want, ..range });
        let mut prober = RangeProber { driver: self, range };
        let found = table.identify(&Sample { name: base, head: &head }, &mut prober);
        found.into_iter().map(|m| if m.name == m.plugin { (m.plugin, None) } else { (m.plugin, Some(m.name)) }).collect()
    }

    /// The encoded fixed state an entry opens with; `None` if its bundle file is not there.
    pub(super) fn entry_fixed(&self, entry: &Entry) -> Option<Vec<u8>> {
        match &entry.fixed {
            FixedChoice::None => Some(self.given(&entry.plugin)),
            FixedChoice::Value(b) => Some(b.clone()),
            FixedChoice::BundleFile(_) => self.plugins.bundle_file(&entry.name).map(|b| enc(&Value::Bytes(&b))),
        }
    }

    pub(super) fn has_profile(&mut self, plugin: &str, name: &str) -> bool {
        self.table().is_some_and(|t| t.entry(name).is_some_and(|e| e.plugin == plugin))
    }

    /// The plugin that a profile belongs to.
    pub(super) fn profile_plugin(&mut self, name: &str) -> Option<String> {
        self.table()?.entry(name).filter(|e| e.name == name).map(|e| e.plugin.clone())
    }

    /// The encoded fixed state of a profile of `plugin`.
    pub(super) fn profile_fixed(&mut self, plugin: &str, name: &str) -> Option<Vec<u8>> {
        let table = self.table()?;
        self.entry_fixed(table.entry(name).filter(|e| e.plugin == plugin)?)
    }
}
