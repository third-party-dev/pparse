//! The scanner skeleton: identify a source from plugin manifests and open it.
//!
//! Identification is data, not code: each plugin (and each profile) declares extensions, magic
//! signatures with offsets, a rank, and the names it supersedes (spec/identification.md). The
//! scanner ranks every entry against a sample of the source, keeps the top rank, drops entries that
//! another top-ranked entry supersedes, and reports what is left, with the fixed state and load
//! policy to open it with. A plugin that declares rank `structure` may be asked to confirm a
//! match with a probe step; the [`Prober`] does that, and none is needed to identify. The memory
//! governor is a later milestone.

use crate::NodeView;
use crate::driver::{Driver, DriverError, Plugins, Policy, RunState, Sources};
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use pparse_cbor::{Limits, Value, decode_value, encode_value};
use pparse_msg::{Extent, Identification, LoadPolicy, Manifest, NodeRef, Rank};

/// How sure an identification is. Declaration order is the order of confidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Confidence {
    /// The name only.
    Extension,
    /// A magic signature matched.
    Magic,
    /// A signature or name matched and the plugin's probe confirmed the structure.
    Structure,
}

fn cap(rank: Rank) -> Confidence {
    match rank {
        Rank::Extension => Confidence::Extension,
        Rank::Magic => Confidence::Magic,
        Rank::Structure => Confidence::Structure,
    }
}

/// The fixed state a match is opened with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FixedChoice {
    /// The plugin's own default: no fixed state.
    None,
    /// A value, as canonical CBOR (a manifest profile's inline fixed state).
    Value(Vec<u8>),
    /// A data file of a schema bundle, named in the registry; the host reads it.
    BundleFile(String),
}

/// A field of a node's value that names a companion file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Companion {
    pub field: String,
    /// The anchor, when its `*` (the stem of the file's own name) goes before the field: `<stem>*`.
    anchor: Option<String>,
}

impl Companion {
    /// The name the field stands for, in a file called `own`; `None` if that name does not fit.
    pub fn file(&self, own: &[u8], field: &str) -> Option<Vec<u8>> {
        let Some(anchor) = &self.anchor else { return Some(field.as_bytes().to_vec()) };
        let (before, after) = anchor.split_once('*')?;
        let stem = own.strip_prefix(before.as_bytes())?.strip_suffix(after.as_bytes())?;
        Some([stem, field.as_bytes()].concat())
    }
}

/// Files with numbered names that are one thing (spec/unipath.md, "Files in numbered parts").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parts {
    /// The text around the two runs of digits, and how long those are.
    text: [String; 3],
    digits: [usize; 2],
    pub number: String,
    pub first: u64,
    pub count: String,
}

impl Parts {
    fn new(p: &pparse_msg::Parts) -> Option<Parts> {
        let (a, rest) = p.name.split_once('#')?;
        let (n, rest) = (1 + rest.len() - rest.trim_start_matches('#').len(), rest.trim_start_matches('#'));
        let (b, rest) = rest.split_once('#')?;
        let (m, c) = (1 + rest.len() - rest.trim_start_matches('#').len(), rest.trim_start_matches('#'));
        if n > 9 || m > 9 || c.contains('#') {
            return None;
        }
        Some(Parts { text: [a.to_string(), b.to_string(), c.to_string()], digits: [n, m], number: p.number.to_string(), first: p.first, count: p.count.to_string() })
    }

    /// The beginning of a file name, the number of the part from 1, and how many there are.
    pub fn split<'n>(&self, name: &'n [u8]) -> Option<(&'n [u8], u64, u64)> {
        let digits = |s: &'n [u8], n: usize| {
            let (rest, d) = s.split_at(s.len().checked_sub(n)?);
            d.iter().try_fold(0u64, |v, c| c.is_ascii_digit().then(|| v * 10 + u64::from(c - b'0'))).map(|v| (rest, v))
        };
        let (rest, count) = digits(name.strip_suffix(self.text[2].as_bytes())?, self.digits[1])?;
        let (rest, number) = digits(rest.strip_suffix(self.text[1].as_bytes())?, self.digits[0])?;
        let base = rest.strip_suffix(self.text[0].as_bytes())?;
        (1 <= number && number <= count).then_some((base, number, count))
    }

    pub fn name(&self, base: &[u8], number: u64, count: u64) -> Vec<u8> {
        let ([a, b, c], [n, m]) = (&self.text, self.digits);
        [base, alloc::format!("{a}{number:0n$}{b}{count:0m$}{c}").as_bytes()].concat()
    }
}

/// One thing a source can be identified as: a plugin or one of its profiles.
#[derive(Clone, Debug)]
pub struct Entry {
    /// The plugin id, or the profile name.
    pub name: String,
    /// The plugin that parses it.
    pub plugin: String,
    pub fixed: FixedChoice,
    pub extensions: Vec<String>,
    /// Signatures, any one of which matches: bytes at an offset from the start.
    pub magic: Vec<(u64, Vec<u8>)>,
    /// The most confident answer this entry can give.
    pub rank: Rank,
    /// Names of entries this one replaces when both are top-ranked.
    pub supersedes: Vec<String>,
    pub load_policy: LoadPolicy,
    /// The fields of a node's value that name a companion file.
    pub companions: Vec<Companion>,
    /// How the files of something in numbered parts are called.
    pub parts: Option<Parts>,
    /// The kind of the nodes that lead to more names in another file.
    pub tree: Option<String>,
    /// The unipath drivers of the plugin (`ns+tar`), in the plugin's own entry.
    pub drivers: Vec<String>,
    /// Older names that find it, too.
    pub aliases: Vec<String>,
    /// Where it could be in unknown bytes. Identification does not look at them.
    /// Which files belong together.
    #[cfg(feature = "hunt")]
    pub claims: Vec<OwnClaim>,
    #[cfg(feature = "hunt")]
    pub tags: Vec<pparse_hunt::OwnTag>,
    /// Who can tell whether a hit is the format.
    #[cfg(feature = "hunt")]
    pub judge: Option<pparse_msg::hunt::Judge>,
}

impl Entry {
    fn new(name: &str, plugin: &str, fixed: FixedChoice, i: &Identification) -> Entry {
        Entry {
            name: name.to_string(),
            plugin: plugin.to_string(),
            fixed,
            extensions: i.extensions.iter().map(|e| e.to_string()).collect(),
            magic: i.magic.iter().map(|(o, b)| (*o, b.to_vec())).collect(),
            rank: i.rank,
            supersedes: i.supersedes.iter().map(|s| s.to_string()).collect(),
            load_policy: i.load_policy,
            companions: i
                .claims
                .iter()
                .filter(|c| !c.by_name)
                .flat_map(|c| c.members.iter().map(|m| (c.anchor, m)))
                .map(|(anchor, (role, pattern))| Companion { field: role.to_string(), anchor: pattern.starts_with("<stem>").then(|| anchor.to_string()) })
                .collect(),
            parts: i.claims.iter().find_map(|c| Parts::new(&c.parts?)),
            tree: i.claims.iter().find_map(|c| c.tree).map(str::to_string),
            drivers: Vec::new(),
            aliases: i.aliases.iter().map(|a| a.to_string()).collect(),
            #[cfg(feature = "hunt")]
            claims: i.claims.iter().map(OwnClaim::new).collect(),
            #[cfg(feature = "hunt")]
            tags: pparse_hunt::tags_of(i),
            #[cfg(feature = "hunt")]
            judge: i.judge,
        }
    }
}

/// What the scanner sees of a source.
#[derive(Clone, Copy, Debug)]
pub struct Sample<'a> {
    /// The base name (extensions are matched against it, ignoring case).
    pub name: &'a str,
    /// The first bytes of the source, from offset 0. See [`Scanner::sample_len`].
    pub head: &'a [u8],
}

/// Confirms a match by running the plugin's probe step.
pub trait Prober {
    /// `Some(true)`: the structure checks out; `Some(false)`: it does not, drop the match;
    /// `None`: no probe available, keep the match at its lower confidence.
    fn probe(&mut self, entry: &Entry, sample: &Sample) -> Option<bool>;
}

/// No probes: matches stay at extension or magic confidence.
pub struct NoProbe;

impl Prober for NoProbe {
    fn probe(&mut self, _: &Entry, _: &Sample) -> Option<bool> {
        None
    }
}

/// An entry that matched, with how well.
#[derive(Clone, Debug)]
pub struct Match {
    pub name: String,
    pub plugin: String,
    pub confidence: Confidence,
    pub fixed: FixedChoice,
    pub load_policy: LoadPolicy,
    pub supersedes: Vec<String>,
}

/// A claim of a manifest, for the list that relates files (spec/hunting.md).
#[cfg(feature = "hunt")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnClaim {
    pub anchor: String,
    pub members: Vec<(String, String)>,
    pub required: Vec<String>,
    pub by_name: bool,
    /// How the names of numbered parts end.
    pub parts: Option<String>,
    pub by_id: Option<OwnById>,
}

/// The fields of a root that say which others it belongs to.
#[cfg(feature = "hunt")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnById {
    pub id: String,
    pub age: Option<String>,
    pub group: String,
    pub needs: String,
}

#[cfg(feature = "hunt")]
impl OwnClaim {
    fn new(c: &pparse_msg::Claim) -> OwnClaim {
        OwnClaim {
            anchor: c.anchor.into(),
            members: c.members.iter().map(|(r, p)| (r.to_string(), p.to_string())).collect(),
            required: c.required.iter().map(|r| r.to_string()).collect(),
            by_name: c.by_name,
            parts: c.parts.map(|p| p.name.into()),
            by_id: c.by_id.map(|b| OwnById { id: b.id.into(), age: b.age.map(Into::into), group: b.group.into(), needs: b.needs.into() }),
        }
    }
}

/// The identification table: entries from manifests and bundles.
#[derive(Clone, Debug, Default)]
pub struct Scanner {
    entries: Vec<Entry>,
}

impl Scanner {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Add a plugin and its manifest profiles. A profile with a `bundle-file` opens with that
    /// file; one with an inline `fixed` opens with it.
    pub fn add_manifest(&mut self, m: &Manifest) {
        self.add_manifest_with(m, |_| true);
    }

    /// The same with only the profiles whose names `keep` accepts.
    pub fn add_manifest_with(&mut self, m: &Manifest, keep: impl Fn(&str) -> bool) {
        let mut own = Entry::new(m.id, m.id, FixedChoice::None, &m.identification);
        own.drivers = m.unipath_drivers.iter().map(|d| d.to_string()).collect();
        self.entries.push(own);
        for (n, p) in m.profiles.iter().enumerate() {
            if !keep(p.name) || m.profiles[..n].iter().any(|q| q.name == p.name) {
                continue;
            }
            let fixed = match (p.bundle_file, &p.fixed) {
                (Some(file), _) => FixedChoice::BundleFile(file.to_string()),
                (None, Value::Null) => FixedChoice::None,
                (None, v) => {
                    let mut b = Vec::new();
                    encode_value(&mut b, v);
                    FixedChoice::Value(b)
                }
            };
            self.entries.push(Entry::new(p.name, m.id, fixed, &p.identification));
        }
    }

    /// Add a profile that a schema bundle supplies for `plugin`, opened with the bundle's `file`.
    pub fn add_bundle_profile(&mut self, plugin: &str, name: &str, file: &str, i: &Identification) {
        self.entries.push(Entry::new(name, plugin, FixedChoice::BundleFile(file.to_string()), i));
    }

    /// An entry by name as a match, for a user who names the parser instead of identifying it.
    pub fn match_for(&self, name: &str) -> Option<Match> {
        let e = self.entry(name)?;
        Some(Match {
            name: e.name.clone(),
            plugin: e.plugin.clone(),
            confidence: Confidence::Extension,
            fixed: e.fixed.clone(),
            load_policy: e.load_policy,
            supersedes: e.supersedes.clone(),
        })
    }

    /// The same table without the entries of plugins that `keep` refuses.
    pub fn retain_plugins(&mut self, mut keep: impl FnMut(&str) -> bool) {
        self.entries.retain(|e| keep(&e.plugin));
    }

    /// An entry by its name, or by an alias.
    pub fn entry(&self, name: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.name == name).or_else(|| self.entries.iter().find(|e| e.aliases.iter().any(|a| a == name)))
    }

    /// The entries with an extension that a name has. Those that any program uses for anything say nothing.
    pub fn named(&self, name: &[u8]) -> impl Iterator<Item = &Entry> {
        let name = String::from_utf8_lossy(name);
        let base = name.rsplit('/').next().unwrap_or(&name).to_ascii_lowercase();
        let says = !base.rsplit_once('.').is_some_and(|(_, x)| ["bin", "dat", "data"].contains(&x));
        self.entries.iter().filter(move |e| says && e.extensions.iter().any(|x| !x.is_empty() && base.ends_with(&x.to_ascii_lowercase())))
    }

    /// What opens a unipath part `kind+name:`: the plugin that declares it, or for `ns` a profile.
    pub fn driver(&self, kind: &str, name: &str) -> Option<&Entry> {
        let declares = |e: &Entry, name: &str| e.drivers.iter().any(|d| d.split_once('+') == Some((kind, name)));
        if let Some(e) = self.entries.iter().find(|e| declares(e, name)) {
            return Some(e);
        }
        // A profile, or a plugin by an alias.
        self.entry(name).filter(|e| if e.name != e.plugin { kind == "ns" } else { e.name != name && declares(e, &e.name) })
    }

    /// How many bytes of the head any magic signature needs; sample at least this much.
    pub fn sample_len(&self) -> usize {
        self.entries.iter().flat_map(|e| e.magic.iter()).map(|(o, b)| (*o as usize).saturating_add(b.len())).max().unwrap_or(0)
    }

    /// Every entry that matches, with its confidence, best first (ties by name). Before any
    /// supersedes is applied: what a debugging view shows.
    pub fn candidates(&self, sample: &Sample, prober: &mut dyn Prober) -> Vec<Match> {
        let mut out = Vec::new();
        for e in &self.entries {
            let magic_hit = e.magic.iter().any(|(o, b)| {
                let start = *o as usize;
                start.checked_add(b.len()).is_some_and(|end| sample.head.get(start..end) == Some(b.as_slice()))
            });
            let name = sample.name.to_ascii_lowercase();
            let ext_hit = e.extensions.iter().any(|x| !x.is_empty() && name.ends_with(&x.to_ascii_lowercase()));
            // A hit never counts for more than the entry says it can know.
            let mut conf = if magic_hit {
                cap(e.rank).min(Confidence::Magic)
            } else if ext_hit {
                Confidence::Extension
            } else {
                continue;
            };
            if e.rank == Rank::Structure {
                match prober.probe(e, sample) {
                    Some(true) => conf = Confidence::Structure,
                    Some(false) => continue,
                    None => {}
                }
            }
            out.push(Match {
                name: e.name.clone(),
                plugin: e.plugin.clone(),
                confidence: conf,
                fixed: e.fixed.clone(),
                load_policy: e.load_policy,
                supersedes: e.supersedes.clone(),
            });
        }
        out.sort_by(|a, b| b.confidence.cmp(&a.confidence).then_with(|| a.name.cmp(&b.name)));
        out
    }

    /// The winners for a source: the top confidence, minus entries another winner supersedes,
    /// by name. Several winners are possible (equal rank, neither supersedes the other).
    pub fn identify(&self, sample: &Sample, prober: &mut dyn Prober) -> Vec<Match> {
        let all = self.candidates(sample, prober);
        let Some(top) = all.first().map(|m| m.confidence) else { return all };
        let top_ranked: Vec<Match> = all.into_iter().filter(|m| m.confidence == top).collect();
        let dropped: Vec<&str> = top_ranked.iter().flat_map(|m| m.supersedes.iter().map(String::as_str)).collect();
        let keep: Vec<Match> = top_ranked.iter().filter(|m| !dropped.contains(&m.name.as_str())).cloned().collect();
        keep
    }

    /// Open an identified source as a root node over `span` and load it as its policy says:
    /// `identify` registers the root and stops, `lazy` too (it loads on demand), `depth n` loads
    /// to depth `n`, `full` loads everything. A depth that the driver's policy already has goes before that. `bundle_file` turns a bundle file name into the
    /// bytes the profile's fixed state holds.
    pub fn open<P: Plugins, S: Sources>(
        &self,
        driver: &mut Driver<P, S, ScanPolicy>,
        m: &Match,
        span: Extent,
        bundle_file: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
    ) -> Result<(NodeRef, RunState), DriverError> {
        let fixed = match &m.fixed {
            FixedChoice::None => {
                let given = driver.given(&m.plugin);
                let given = decode_value(&given, &Limits::DEFAULT).map_err(|e| DriverError::Store(crate::Error::Cbor(e)))?;
                return self.open_with(driver, m, span, &given);
            }
            FixedChoice::Value(b) => decode_value(b, &Limits::DEFAULT).map_err(|e| DriverError::Store(crate::Error::Cbor(e)))?,
            FixedChoice::BundleFile(name) => match bundle_file(name) {
                Some(bytes) => return self.open_with(driver, m, span, &Value::Bytes(&bytes)),
                None => return Err(DriverError::UnknownParser),
            },
        };
        self.open_with(driver, m, span, &fixed)
    }

    fn open_with<P: Plugins, S: Sources>(
        &self,
        driver: &mut Driver<P, S, ScanPolicy>,
        m: &Match,
        span: Extent,
        fixed: &Value,
    ) -> Result<(NodeRef, RunState), DriverError> {
        let root = driver.add_root(&m.plugin, fixed, &Value::Null, span)?;
        match m.load_policy {
            LoadPolicy::Identify | LoadPolicy::Lazy => Ok((root, RunState::Idle)),
            LoadPolicy::Depth(n) => {
                let n = usize::try_from(n).unwrap_or(usize::MAX);
                driver.policy_mut().depth.get_or_insert(n);
                Ok((root, driver.load_all(root)?))
            }
            LoadPolicy::Full => Ok((root, driver.load_all(root)?)),
        }
    }
}

/// The driver policy the scanner sets from a match's load policy: children down to `depth`,
/// or everything when `None`. `required` children load regardless (rule 9).
#[derive(Clone, Copy, Debug, Default)]
pub struct ScanPolicy {
    pub depth: Option<usize>,
}

impl Policy for ScanPolicy {
    fn load_child(&mut self, depth: usize, _: &NodeView) -> bool {
        self.depth.is_none_or(|limit| depth <= limit)
    }
}
