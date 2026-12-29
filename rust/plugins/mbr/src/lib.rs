//! The mbr parser plugin: the partition table of a PC's disk, with the chain of logical partitions. Format notes: docs/formats/FORMAT-mbr.md; what the nodes are called: spec/disks.md.
//!
//! The root is `{variant, signature, sector_size, parts}`. Child number N is partition N, as Linux counts them: 1 to 4 are the places of the table, and logical partitions begin at 5. Each is an `entry`
//! `{index, type, type_name, active}` whose span is the partition. The extended partition only holds others, so it has its place as `{offset, size}` and no bytes of its own. Behind them are `area` nodes for the boot code,
//! the tables of the logical partitions, and the gaps.
//!
//! Nothing is an error that Linux reads: a chain that comes back to itself ends there, with an error on the extended partition, as does one that breaks.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod judge;
mod table;

use alloc::vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::disk::Disk;
use pparse_sdk::msg::hunt::{Number, Tag, Test};
use pparse_sdk::msg::*;
use pparse_sdk::walk::probe_head;
use pparse_sdk::{Judged, Plugin, Probe, export_plugin};
use table::{HEAD, MARK, Mbr, plausible};

#[derive(Default)]
struct Plug(Disk<Mbr>);

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        let state = |t: Tag<'static>, at| t.required(at, Number::U8, Test::In(vec![0, 0x80]));
        Manifest {
            id: "mbr",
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
                tags: Some(vec![[-64, -48, -32, -16].into_iter().fold(Tag::at("table", 510, MARK), state)]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["dev+mbr"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    const JUDGES: bool = true;

    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        // The mark is at 510, and the host only asks if the table's first byte is inside.
        judge::judge(offset.saturating_sub(510), input)
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_head(input, HEAD, |b| Probe::Is(plausible(b)))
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

export_plugin!(pparse_plugin_v1_mbr, Plug);
