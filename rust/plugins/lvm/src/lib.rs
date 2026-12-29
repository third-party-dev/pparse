//! The lvm parser plugin: physical volumes of LVM 2 and what is on them. Format notes: docs/formats/FORMAT-lvm.md; what the nodes are called: spec/disks.md.
//!
//! The root is `{uuid, size, group, group_uuid, seqno, extent_size, volumes, missing, history}`. The children are the `area` "table", then an `entry` `{index, name, uuid, size, type, complete, visible, crtime, tags}`
//! for each logical volume of the group, with its range or with a child `data`, and the areas of the volume that none of them has. The other physical volumes of the group are given as `volumes`.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod group;
mod map;
mod text;
mod thin;
mod volume;

use alloc::vec;
use group::Lvm;
use pparse_sdk::cbor::Value;
use pparse_sdk::disk::{Disk, GIVEN};
use pparse_sdk::msg::hunt::{Candidate, End, Number, Tag, Test, Verdict};
use pparse_sdk::msg::*;
use pparse_sdk::reads::{Miss, Reads};
use pparse_sdk::walk::{File, probe_head};
use pparse_sdk::{Judged, Mapping, Plugin, Probe, export_plugin};
use volume::{FIRST, MARK, Volume};

#[derive(Default)]
struct Plug(Disk<Lvm>);

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "lvm",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser, Role::Map],
            identification: Identification {
                extensions: vec![],
                magic: vec![(512, MARK), (0, MARK), (1024, MARK), (1536, MARK), (0, FIRST)],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![Claim {
                    anchor: "*",
                    members: vec![],
                    required: vec![],
                    parts: None,
                    tree: None,
                    by_name: false,
                    by_id: Some(ById { id: "uuid", age: Some("seqno"), group: "group_uuid", needs: "volumes" }),
                }],
                container: Some(Container { enumerates: true, random_access: true }),
                mime: None,
                tags: Some(vec![
                    // "LVM2", in the kind of the label, and its sector.
                    Tag::anywhere("label", MARK).required(24, Number::U32Le, Test::In(vec![0x324d_564c])).required(8, Number::U32Le, Test::Range(0, 3)),
                ]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["dev+lvm"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 256,
            takes: vec![GIVEN],
        }
    }

    const JUDGES: bool = true;

    /// The header has the length of the volume.
    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        let span = input.span;
        let space = (span.offset + span.length).saturating_sub(offset);
        let mut reads = Reads::default();
        reads.take(input, 1, span.offset + span.length);
        let f = File::new(&reads, offset, space);
        let b = match f.get(0, 512) {
            Ok(b) => b,
            Err(Miss::Need) => {
                return match reads.request(input, 1) {
                    pparse_sdk::pool::PReq::Bytes { ranges, .. } => Judged::Read(ranges.into_iter().map(|r| (1, r)).collect()),
                    _ => Judged::Is(Verdict::No),
                };
            }
            Err(Miss::Cut) => return Judged::Is(Verdict::No),
        };
        let sector = b.get(8).copied().unwrap_or(0).into();
        let found = Volume::parse(b, sector).filter(|v| v.right).and_then(|v| Some((v, offset.checked_sub(sector * 512).filter(|s| *s >= span.offset)?)));
        let Some((v, start)) = found else { return Judged::Is(Verdict::No) };
        let space = span.offset + span.length - start;
        let mut evidence = vec!["label"];
        evidence.extend((v.size > space).then_some("cut"));
        Judged::Is(Verdict::Candidate(Candidate { start, length: v.size.min(space).max((sector + 1) * 512), end: End::Claimed, checked: 512, part: false, evidence, variant: None }))
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_head(input, 2048, |b| {
            // The volume of LVM 1 says that its header is at 0 and has 1,024 bytes.
            let first = b.starts_with(FIRST) && b.get(4..12) == Some(&[0, 0, 0, 0, 0, 4, 0, 0]);
            Probe::Is(first || b.chunks(512).zip(0..).any(|(s, n)| Volume::parse(s, n).is_some()))
        })
    }

    fn new() -> Self {
        Plug::default()
    }

    fn fixed(&mut self, value: &Value<'_>) -> Result<(), StepError<'static>> {
        self.0.fixed(value);
        Ok(())
    }

    const MAPS: bool = true;

    fn map<'a>(&'a mut self, offset: u64, length: u64, _note: &[u64], input: &'a Input<'a>) -> Mapping<'a> {
        self.0.map(offset, length, input)
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.0.step(input)
    }
}

export_plugin!(pparse_plugin_v1_lvm, Plug);
