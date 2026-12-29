//! The squashfs parser plugin: version 4.0 with all its compressions. Format notes: docs/formats/FORMAT-squashfs.md; what the nodes are called: spec/disks.md.
//!
//! The root is `{version, compression, block_size, inodes, fragments, size, crtime}`. Its children are an `entry` for each name of a file, with its full path. The bytes are unpacked where somebody reads them, one block at a time. Of
//! an older version there is only `{version, byte_order, size}`.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod judge;
mod sb;
mod table;
mod walk;

use alloc::vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::fs::Files;
use pparse_sdk::msg::hunt::{Number, Tag, Test};
use pparse_sdk::msg::*;
use pparse_sdk::walk::probe_head;
use pparse_sdk::{Judged, Plugin, Probe, export_plugin};
use sb::{MAGIC, Old, SWAPPED, Sb};
use walk::Squash;

#[derive(Default)]
struct Plug {
    files: Files<Squash>,
}

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "squashfs",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser, Role::Map],
            identification: Identification {
                extensions: vec![".squashfs", ".sqfs", ".sfs", ".snap"],
                magic: vec![(0, MAGIC), (0, SWAPPED)],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: true }),
                mime: Some("application/vnd.squashfs"),
                tags: Some(vec![
                    Tag::at("superblock", 0, MAGIC).required(28, Number::U16Le, Test::Range(1, 4)).required(30, Number::U16Le, Test::Range(0, 1)),
                    Tag::at("old", 0, SWAPPED).required(28, Number::U16Be, Test::Range(1, 3)).required(30, Number::U16Be, Test::Range(0, 1)),
                ]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+squashfs"],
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
        probe_head(input, 128, |b| Probe::Is(Sb::parse(b).is_some() || Old::parse(b).is_some()))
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

export_plugin!(pparse_plugin_v1_squashfs, Plug);
