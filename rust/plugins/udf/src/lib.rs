//! The udf parser plugin. Format notes: docs/formats/FORMAT-udf.md; what the nodes are called: spec/disks.md.
//!
//! The root is `{variant, partitions, label, volume, volume_set, crtime, application, block_size, blocks, size, state, hybrid, free_areas, free}`; `variant` is the revision, such as `2.01`. Its children are an `entry` for each file and
//! directory, with its full path. Named streams are files below `[streams]/`, with the path of the file that they belong to. Then come the deleted files, and the areas.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod icb;
mod judge;
mod tag;
mod volume;
mod walk;

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::fs::Files;
use pparse_sdk::msg::hunt::Tag;
use pparse_sdk::msg::*;
use pparse_sdk::{Judged, Plugin, Probe, export_plugin};
use volume::{AREA, FIRST, SECTOR, SIZES};
use walk::Udf;

#[derive(Default)]
struct Plug {
    files: Files<Udf>,
}

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "udf",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser, Role::Map],
            identification: Identification {
                extensions: vec![".udf"],
                magic: vec![(AREA + 1, b"BEA01"), (AREA + 1, b"CD001")],
                rank: Rank::Structure,
                // Many discs have both, and some that ISO 9660 can read hold only a note there that says to use UDF.
                supersedes: vec!["iso9660", "mbr", "gpt"],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: true }),
                mime: Some("application/x-udf-image"),
                tags: Some(vec![Tag::at("recognition", AREA, b"\0BEA01\x01")]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+udf"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    const JUDGES: bool = true;

    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        judge::judge(offset, input)
    }

    /// A disc without the marks of ISO 9660 has to say NSR behind BEA01. One with them needs an anchor, too: without it, the other file system is all that can be read.
    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        let span = input.span;
        let ask = |id, at: u64, n: u64| (id, Range { source: span.source, offset: span.offset + at.min(span.length), length: n.min(span.length - at.min(span.length)) });
        let window = |id| input.windows.iter().find(|w| w.request == id).map(|w| w.data);
        let marks = ask(1, AREA, 32 * SECTOR);
        let Some(b) = window(1) else { return Probe::Read(vec![marks]) };
        let Some(iso) = tag::is_marked(b) else { return Probe::Is(false) };
        if !iso {
            return Probe::Is(true);
        }
        let last = span.length / SECTOR;
        let places = SIZES.iter().map(|s| (*s, FIRST)).chain([(SECTOR, last.saturating_sub(1)), (SECTOR, last.saturating_sub(FIRST + 1))]);
        if window(2).is_none() {
            let asks = places.zip(2..).map(|((size, n), id)| ask(id, n * size, 512));
            return Probe::Read([marks].into_iter().chain(asks).collect::<Vec<_>>());
        }
        Probe::Is(places.zip(2..).any(|((_, n), id)| window(id).is_some_and(|b| tag::is_anchor(b, n))))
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

export_plugin!(pparse_plugin_v1_udf, Plug);
