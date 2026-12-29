//! The vfat parser plugin: FAT12, FAT16 and FAT32 with long names. Format notes: docs/formats/FORMAT-vfat.md; what the nodes are called: spec/disks.md.
//!
//! The root is `{variant, label, uuid, sector_size, block_size, blocks, size, state, copy, free_areas, free}`. Its children are an `entry` for each file and directory, with its full path, and its bytes are its clusters. Deleted
//! entries are in the list `deleted`: what is left of their names and sizes, and no bytes, since nobody knows which clusters they had. Then come the areas.
//!
//! The times are the local time of a computer that nobody knows, so they are text.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod boot;
mod names;
mod walk;

use alloc::vec;
use boot::{Boot, MARK};
use pparse_sdk::archive::Opts;
use pparse_sdk::cbor::Value;
use pparse_sdk::fs::Files;
use pparse_sdk::msg::hunt::{Candidate, End, Number, Tag, Test, Verdict};
use pparse_sdk::msg::*;
use pparse_sdk::walk::probe_head;
use pparse_sdk::{Judged, Plugin, Probe, export_plugin};
use walk::Fat;

#[derive(Default)]
struct Plug {
    files: Files<Fat>,
    opts: Opts,
}

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        // Where a number is, seen from the mark at 510.
        let at = |n: i64| n - 510;
        Manifest {
            id: "vfat",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![],
                magic: vec![(510, MARK)],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: true }),
                mime: None,
                tags: Some(vec![
                    Tag::at("boot", 510, MARK)
                        .required(at(11), Number::U16Le, Test::In(vec![512, 1024, 2048, 4096]))
                        .required(at(13), Number::U8, Test::In(vec![1, 2, 4, 8, 16, 32, 64, 128]))
                        .required(at(16), Number::U8, Test::Range(1, 4))
                        .required(at(21), Number::U8, Test::Range(0xf0, 0xff)),
                ]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+vfat"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    const JUDGES: bool = true;

    /// The table of clusters has to begin as one does. Then the boot sector says how long the file system is.
    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        let span = input.span;
        let start = offset.saturating_sub(510);
        let space = span.offset.saturating_add(span.length).saturating_sub(start);
        let window = |id| input.windows.iter().find(|w| w.request == id).map(|w| w.data);
        let ask = |id, at: u64, n: u64| (id, Range { source: span.source, offset: start + at.min(space), length: n.min(space - at.min(space)) });
        let Some(b) = window(1) else { return Judged::Read(vec![ask(1, 0, 512)]) };
        let Some(boot) = Boot::parse(b) else { return Judged::Is(Verdict::No) };
        let Some(row) = window(2) else { return Judged::Read(vec![ask(1, 0, 512), ask(2, boot.table, 4)]) };
        let cut = boot.end > space;
        if !boot.first_row(row) && !(cut && row.len() < 4) {
            return Judged::Is(Verdict::No);
        }
        let (evidence, end) = if cut { (vec!["boot-sector", "cut"], End::Claimed) } else { (vec!["boot-sector", "table"], End::Exact) };
        Judged::Is(Verdict::Candidate(Candidate { start, length: boot.end.min(space), end, checked: 512.min(space), part: false, evidence, variant: None }))
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_head(input, 512, |b| Probe::Is(Boot::parse(b).is_some()))
    }

    fn new() -> Self {
        Plug::default()
    }

    fn fixed(&mut self, value: &Value<'_>) -> Result<(), StepError<'static>> {
        self.opts = Opts::default();
        self.opts.set(value);
        Ok(())
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.files.step(&self.opts, input)
    }
}

export_plugin!(pparse_plugin_v1_vfat, Plug);
