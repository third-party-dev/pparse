//! The android_ota parser plugin: `payload.bin`, the update of an Android device with all its partitions. Format notes: docs/formats/FORMAT-android_ota.md; what the nodes are called: spec/disks.md.
//!
//! The root is `{variant, version, minor_version, block_size, max_timestamp, partial, groups}`. Its first child is the table, and then comes an `entry` `{index, name, size, operations, sha256}` for each partition. One of a full update is a mapped source: an operation is unpacked where somebody reads it.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod layout;
mod manifest;

use alloc::vec;
use layout::Package;
use manifest::{HEAD, Head, MARK, Manifest as Contents};
use pparse_sdk::cbor::Value;
use pparse_sdk::disk::Disk;
use pparse_sdk::msg::hunt::{Candidate, End, Number, Tag, Test, Verdict};
use pparse_sdk::msg::*;
use pparse_sdk::walk::{judge_file, probe_head};
use pparse_sdk::{Judged, Mapping, Plugin, Probe, export_plugin};

#[derive(Default)]
struct Plug(Disk<Package>);

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "android_ota",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser, Role::Map],
            identification: Identification {
                extensions: vec![],
                magic: vec![(0, MARK)],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: true }),
                mime: None,
                // The version has eight bytes.
                tags: Some(vec![Tag::at("header", 0, MARK).required(4, Number::U32Be, Test::Range(0, 0)).required(8, Number::U32Be, Test::Range(2, 2))]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["dev+android-ota"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    const JUDGES: bool = true;

    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        judge_file(input, |f| {
            let f = f.from(offset - input.span.offset);
            let Some(h) = Head::parse(f.get(0, HEAD)?).filter(|h| h.version == 2) else { return Ok(Verdict::No) };
            let (mut end, mut right) = (h.base(), false);
            let mut evidence = vec!["header"];
            if HEAD + h.manifest <= f.end() {
                let m = Contents::read(&f, &h)?;
                if m.damaged || !m.right() || m.partitions.is_empty() {
                    return Ok(Verdict::No);
                }
                evidence.push("manifest");
                (end, right) = (end.saturating_add(m.end()), true);
            }
            evidence.extend((end > f.end()).then_some("cut"));
            let kind = if right && end <= f.end() { End::Exact } else { End::Claimed };
            Ok(Verdict::Candidate(Candidate { start: offset, length: end.min(f.end()), end: kind, checked: HEAD, part: false, evidence, variant: None }))
        })
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_head(input, HEAD, |b| Probe::Is(Head::parse(b).is_some()))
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

export_plugin!(pparse_plugin_v1_android_ota, Plug);
