//! The cue parser plugin: the text that says which tracks are in the image of a CD. Format notes: docs/formats/FORMAT-rawcd.md; what the nodes are called: spec/disks.md.
//!
//! The root is `{title, performer, songwriter, catalog, tracks, files}`. Child number N is the track at place N: an `entry` `{name, index, type, mode, file, sector_size, first, offset, length, title, performer, songwriter, isrc}`. `file` is a companion, and the track has
//! `length` bytes of it from `offset` on, or all to its end.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod sheet;

use alloc::vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::disk::Disk;
use pparse_sdk::msg::*;
use pparse_sdk::walk::probe_head;
use pparse_sdk::{Plugin, Probe, export_plugin};
use sheet::Cue;

/// How much the probe reads.
const HEAD: u64 = 16 << 10;

#[derive(Default)]
struct Plug(Disk<Cue>);

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "cue",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![".cue"],
                magic: vec![],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![Claim { anchor: "*.cue", members: vec![("file", "*")], required: vec![], parts: None, tree: None, by_name: false, by_id: None }],
                container: None,
                mime: Some("application/x-cue"),
                tags: Some(vec![]),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+cue"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_head(input, HEAD, |b| sheet::is(b, input.span.length <= HEAD).map_or(Probe::Unknown, Probe::Is))
    }

    fn new() -> Self {
        Plug::default()
    }

    fn fixed(&mut self, _: &Value<'_>) -> Result<(), StepError<'static>> {
        Ok(())
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.0.step(input)
    }
}

export_plugin!(pparse_plugin_v1_cue, Plug);
