//! The ext4 parser plugin: ext2, ext3 and ext4. Format notes: docs/formats/FORMAT-ext4.md; what the nodes are called: spec/disks.md.
//!
//! The root is `{variant, label, last_mounted, uuid, block_size, blocks, size, inodes, state, features, free_areas, free}`. Its children are an `entry` for each name of a file, with its full path. The bytes are the file's blocks, with zeros
//! where it has holes. Then come the areas.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod inode;
mod journal;
mod judge;
mod map;
mod sb;
mod walk;
mod xattr;

use alloc::vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::fs::Files;
use pparse_sdk::msg::hunt::{Number, Tag, Test};
use pparse_sdk::msg::*;
use pparse_sdk::walk::probe_head;
use pparse_sdk::{Judged, Plugin, Probe, export_plugin};
use sb::MARK;
use walk::Ext;

#[derive(Default)]
struct Plug {
    files: Files<Ext>,
}

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "ext4",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser, Role::Map],
            identification: Identification {
                extensions: vec![],
                magic: vec![(1080, MARK)],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: true }),
                mime: None,
                // Seen from the mark: the size of a block, the first block, the state, and the revision.
                tags: Some(vec![
                    Tag::at("superblock", 1080, MARK)
                        .required(-32, Number::U32Le, Test::Range(0, 6))
                        .required(-36, Number::U32Le, Test::Range(0, 1))
                        .required(2, Number::U16Le, Test::Range(0, 7))
                        .required(20, Number::U32Le, Test::Range(0, 1)),
                ]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+ext4", "ns+ext3", "ns+ext2"],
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
        probe_head(input, 2048, |b| Probe::Is(walk::plausible(b)))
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

export_plugin!(pparse_plugin_v1_ext4, Plug);
