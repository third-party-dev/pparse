//! The rawcd parser plugin: images of CDs with whole sectors, 2,352 bytes in place of the 2,048 that programs see. Format notes: docs/formats/FORMAT-rawcd.md; what the nodes are called: spec/disks.md.
//!
//! The root is `{sector_size, sectors, first, tracks}`. Child number N is track N: an `entry` `{index, type, mode, first, sectors, offset, size}`. A track of data has a child `data`, a mapped source with the bytes of its sectors one after another.
//! The profile `rawcd-checked` reads all sectors and compares their checksums: `damaged` counts those that are wrong, and `damaged_sectors` lists the first ones.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod judge;
mod sector;
mod walk;

use alloc::vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::fs::Files;
use pparse_sdk::msg::hunt::{Number, Tag, Test};
use pparse_sdk::msg::*;
use pparse_sdk::{Judged, Plugin, Probe, export_plugin};
use sector::{HEADLESS, SYNC};
use walk::Cd;

/// The mark of ISO 9660 in an image of sectors without their first 16 bytes.
const DISC: u64 = 16 * HEADLESS + 9;

#[derive(Default)]
struct Plug {
    files: Files<Cd>,
}

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "rawcd",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser, Role::Map],
            identification: Identification {
                extensions: vec![],
                magic: vec![(0, SYNC), (DISC, b"CD001")],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: true }),
                mime: None,
                tags: Some(vec![Tag::at("sync", 0, SYNC).required(15, Number::U8, Test::Range(0, 2)).required(13, Number::U8, Test::Range(0, 0x59)).required(14, Number::U8, Test::Range(0, 0x74))]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![Profile {
                name: "rawcd-checked",
                fixed: Value::Map(vec![(Value::Text("view"), Value::Text("checked"))]),
                bundle_file: None,
                identification: Identification { extensions: vec![], magic: vec![], rank: Rank::Extension, supersedes: vec![], load_policy: LoadPolicy::Full, claims: vec![], ..Default::default() },
            }],
            unipath_drivers: vec!["dev+rawcd"],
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

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        let span = input.span;
        let ask = |id, at: u64, n: u64| (id, Range { source: span.source, offset: span.offset + at.min(span.length), length: n.min(span.length - at.min(span.length)) });
        let window = |id| input.windows.iter().find(|w| w.request == id).map_or(&[][..], |w| w.data);
        if input.windows.is_empty() {
            return Probe::Read(vec![ask(1, 0, 16), ask(2, DISC - 9, 16)]);
        }
        let b = window(2);
        Probe::Is(sector::head(window(1)).is_some() || b.len() == 16 && b[..4] == b[4..8] && &b[9..14] == b"CD001")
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

export_plugin!(pparse_plugin_v1_rawcd, Plug);
