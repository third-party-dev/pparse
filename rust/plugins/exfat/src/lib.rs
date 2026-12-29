//! The exfat parser plugin. Format notes: docs/formats/FORMAT-exfat.md; what the nodes are called: spec/disks.md.
//!
//! The root is `{variant, uuid, sector_size, block_size, blocks, size, state, copy, label, guid, bitmap, free_areas, free}`. Its children are an `entry` for each file and directory, with its full path, and its bytes are its clusters, with
//! zeros for what was never written. Deleted entries are in the list `deleted`, without bytes. Then come the areas.
//!
//! A time is a number if the entry says its time zone, and text otherwise.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod boot;
mod set;
mod walk;

use alloc::vec;
use boot::{Boot, FIRST_ROWS, MARK};
use pparse_sdk::cbor::Value;
use pparse_sdk::fs::Files;
use pparse_sdk::msg::hunt::{Candidate, End, Number, Tag, Test, Verdict};
use pparse_sdk::msg::*;
use pparse_sdk::walk::probe_head;
use pparse_sdk::{Judged, Plugin, Probe, export_plugin};
use walk::Exfat;

#[derive(Default)]
struct Plug {
    files: Files<Exfat>,
}

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "exfat",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser, Role::Map],
            identification: Identification {
                extensions: vec![],
                magic: vec![(3, MARK)],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: true }),
                mime: None,
                tags: Some(vec![Tag::at("boot", 3, MARK).required(105, Number::U8, Test::In(vec![9, 10, 11, 12])).required(107, Number::U8, Test::Range(1, 2))]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+exfat"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    const JUDGES: bool = true;

    /// The table of clusters has to begin as one does: the copy of the boot region, 12 sectors later, has none at that place. Then the boot sector says how long the file system is.
    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        let span = input.span;
        let start = offset.saturating_sub(3);
        let space = span.offset.saturating_add(span.length).saturating_sub(start);
        let window = |id| input.windows.iter().find(|w| w.request == id).map(|w| w.data);
        let ask = |id, at: u64, n: u64| (id, Range { source: span.source, offset: start + at.min(space), length: n.min(space - at.min(space)) });
        let Some(b) = window(1) else { return Judged::Read(vec![ask(1, 0, 512)]) };
        let Some(boot) = Boot::parse(b) else { return Judged::Is(Verdict::No) };
        let region = boot.sector * 12;
        let (Some(row), Some(all)) = (window(2), window(3)) else { return Judged::Read(vec![ask(1, 0, 512), ask(2, boot.table, 8), ask(3, 0, region)]) };
        let cut = boot.end > space;
        if row != FIRST_ROWS && !(cut && row.len() < 8) {
            return Judged::Is(Verdict::No);
        }
        let mut evidence = vec!["boot-sector"];
        let right = all.len() as u64 == region && boot::right(all);
        evidence.extend(right.then_some("checksum"));
        evidence.push(if cut { "cut" } else { "table" });
        let end = if cut { End::Claimed } else { End::Exact };
        Judged::Is(Verdict::Candidate(Candidate { start, length: boot.end.min(space), end, checked: if right { region } else { 512.min(space) }, part: false, evidence, variant: None }))
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_head(input, 512, |b| Probe::Is(Boot::parse(b).is_some()))
    }

    fn new() -> Self {
        Plug::default()
    }

    fn fixed(&mut self, value: &Value<'_>) -> Result<(), StepError<'static>> {
        self.files.fixed(value);
        Ok(())
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.files.step(input)
    }
}

export_plugin!(pparse_plugin_v1_exfat, Plug);
