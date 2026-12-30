//! The ubi parser plugin: the layer between a raw flash chip and the file systems on it. Format notes: docs/formats/FORMAT-ubi.md; what the nodes are called: spec/disks.md.
//!
//! The root is `{version, image, block_size, data_size, blocks, free, old, damaged, erased}`. Child number N is volume N, an `entry` `{index, name, type, size, blocks, written}` with a child `data`, whose bytes are put together from the erase
//! blocks. Where a dynamic volume was never written, it has `ff` in all bytes, as on the device.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod head;
mod image;

use alloc::vec;
use head::{EC, Ec, LENGTH};
use image::{Ubi, block_size, count};
use pparse_sdk::cbor::Value;
use pparse_sdk::disk::Disk;
use pparse_sdk::flash::spare;
use pparse_sdk::msg::hunt::{Candidate, End, Number, Tag, Test, Verdict};
use pparse_sdk::msg::*;
use pparse_sdk::walk::{judge_file, probe_head};
use pparse_sdk::{Judged, Mapping, Plugin, Probe, export_plugin};

/// Blocks whose headers a judge reads.
const BLOCKS: u64 = 1500;

#[derive(Default)]
struct Plug(Disk<Ubi>);

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "ubi",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser, Role::Map],
            identification: Identification {
                extensions: vec![".ubi"],
                magic: vec![(0, EC)],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: true }),
                mime: None,
                // The version, and where the other header and the bytes are.
                tags: Some(vec![Tag::at("block", 0, EC).required(4, Number::U8, Test::Range(1, 1)).required(16, Number::U32Be, Test::Range(64, 1 << 20)).required(20, Number::U32Be, Test::Range(128, 1 << 20))]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["dev+ubi"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    const JUDGES: bool = true;

    /// Every erase block begins like the first one. The parser finds out how many there are.
    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        let at = offset - input.span.offset;
        judge_file(input, |f| {
            let f = f.from(at);
            let Some(first) = Ec::parse(f.up_to(0, LENGTH)?) else { return Ok(Verdict::No) };
            let mut evidence = vec!["header", "checksum"];
            let size = block_size(&f, &first)?;
            // With the spare bytes of the pages between them, no block is where it should be: that is for the parser of such a dump.
            if size.is_none() && spare(&f)?.is_some() {
                return Ok(Verdict::No);
            }
            evidence.push(if size.is_some() { "blocks" } else { "cut" });
            // Of a large chip, only the parser knows the end.
            let count = if let Some(s) = size { count(&f, &first, s, BLOCKS)? } else { None };
            let (length, end) = match (count, size) {
                (Some(n), Some(s)) if n * s <= f.end() => (n * s, End::Exact),
                (Some(_), _) => (f.end(), End::Claimed),
                _ => (f.end(), End::Open),
            };
            Ok(Verdict::Candidate(Candidate { start: offset, length, end, checked: LENGTH, part: false, evidence, variant: None }))
        })
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_head(input, LENGTH, |b| Probe::Is(Ec::parse(b).is_some()))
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

export_plugin!(pparse_plugin_v1_ubi, Plug);
