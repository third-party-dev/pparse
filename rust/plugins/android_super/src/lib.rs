//! The android_super parser plugin: the partition of Android in which the logical ones are, such as system and vendor. Format notes: docs/formats/FORMAT-android_super.md; what the nodes are called: spec/disks.md.
//!
//! The root is `{variant, version, block_size, metadata_size, slots, size, virtual_ab, devices, groups}`. Its first child is the table, and then comes an `entry` `{index, name, size, group, slots, attributes}` for each partition. If they lie on several devices, the others are given as `volumes`.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod layout;
mod table;

use alloc::vec;
use alloc::vec::Vec;
use layout::Super;
use pparse_sdk::cbor::Value;
use pparse_sdk::disk::{Disk, GIVEN};
use pparse_sdk::msg::hunt::{Candidate, End, Tag, Verdict};
use pparse_sdk::msg::*;
use pparse_sdk::walk::{Stop, judge_file, probe_head};
use pparse_sdk::{Judged, Mapping, Plugin, Probe, export_plugin};
use table::{FREE, MARK, Metadata, SHAPE, Shape};

#[derive(Default)]
struct Plug(Disk<Super>);

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "android_super",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser, Role::Map],
            identification: Identification {
                extensions: vec![],
                magic: vec![(FREE, MARK), (0, MARK)],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: true }),
                mime: None,
                tags: Some(vec![Tag::at("geometry", FREE, MARK), Tag::at("empty", 0, MARK)]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["dev+android-super"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 256,
            takes: vec![GIVEN],
        }
    }

    const JUDGES: bool = true;

    /// The table of the first slot has the size of the partition.
    fn judge(&mut self, tag: &str, offset: u64, input: &Input) -> Judged {
        let empty = tag == "empty";
        let Some(start) = (offset - input.span.offset).checked_sub(if empty { 0 } else { FREE }) else { return Judged::Is(Verdict::No) };
        judge_file(input, |f| {
            // The second copy of the header, with the table behind it, looks like an image without partitions.
            if empty && start >= SHAPE && f.get(start - SHAPE, 8)? == MARK {
                return Ok(Verdict::No);
            }
            let f = f.from(start);
            let mut faults = Vec::new();
            let shape = match Shape::read(&f, &mut faults) {
                Ok(s) => s,
                Err(Stop::Miss(m)) => return Err(m),
                Err(_) => return Ok(Verdict::No),
            };
            // Of an image without partitions, the first copy of the header is where the second one of another can be.
            if (shape.slots == 0) != empty || !faults.is_empty() && empty {
                return Ok(Verdict::No);
            }
            let shape = Shape { slots: shape.slots.min(2), ..shape };
            let found = Metadata::read(&f, &shape, &mut faults)?;
            let Some((_, m)) = found.first() else { return Ok(Verdict::No) };
            let size = if empty { m.length } else { m.devices.first().map_or(0, |d| d.size) };
            let mut evidence = vec!["geometry", "metadata", "sha256"];
            evidence.extend((size > f.end()).then_some("cut"));
            // The size is among what the checksum is of.
            let end = if size > f.end() { End::Claimed } else { End::Exact };
            Ok(Verdict::Candidate(Candidate { start: input.span.offset + start, length: size.min(f.end()), end, checked: FREE, part: false, evidence, variant: empty.then_some("empty") }))
        })
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_head(input, FREE + 8, |b| Probe::Is(b.starts_with(MARK) || b.get(FREE as usize..).is_some_and(|b| b.starts_with(MARK))))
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

export_plugin!(pparse_plugin_v1_android_super, Plug);
