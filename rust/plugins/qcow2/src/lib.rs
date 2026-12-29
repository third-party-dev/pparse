//! The qcow2 parser plugin: disks of QEMU. Format notes: docs/formats/FORMAT-qcow2.md; what the nodes are called: spec/disks.md.
//!
//! The root is `{variant, version, size, cluster_size, backing_file, backing_format, data_file, encryption, compression, state, features, snapshots}`. Its first child is an `entry` `{index: 0, size}` with the disk, whose
//! bytes are where the tables say it. Then comes one `{index, id, name, size, crtime, state_size}` for each snapshot, with a disk of its own, and at last a node `data` with the first disk again, as the bytes of the root.
//! What the image is built on is given as `volumes`: the file with its clusters, if it has one, and the images under it, from the top.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod head;
mod image;

use alloc::vec;
use head::{Head, MARK, PLACE, b64};
use image::Qcow;
use pparse_sdk::cbor::Value;
use pparse_sdk::disk::{Disk, GIVEN};
use pparse_sdk::msg::hunt::{Candidate, End, Number, Tag, Test, Verdict};
use pparse_sdk::msg::*;
use pparse_sdk::reads::{Miss, Reads};
use pparse_sdk::walk::{File, probe_head};
use pparse_sdk::{Judged, Mapping, Plugin, Probe, export_plugin};

#[derive(Default)]
struct Plug(Disk<Qcow>);

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "qcow2",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser, Role::Map],
            identification: Identification {
                extensions: vec![".qcow2", ".qcow"],
                magic: vec![(0, MARK)],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: true }),
                mime: Some("application/x-qemu-disk"),
                tags: Some(vec![Tag::at("header", 0, MARK).required(4, Number::U32Be, Test::Range(1, 3))]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["dev+qcow2"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 256,
            takes: vec![GIVEN],
        }
    }

    const JUDGES: bool = true;

    /// The end is that of the last cluster that is in use, by the counts of the references. Version 1 has none, and nothing that says where it ends.
    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        let span = input.span;
        let no = Judged::Is(Verdict::No);
        let space = (span.offset + span.length).saturating_sub(offset);
        let mut reads = Reads::default();
        reads.take(input, 1, span.offset + span.length);
        let f = File::new(&reads, offset, space);
        let found = f.up_to(0, 112).map(Head::parse).and_then(|h| {
            let Some(h) = h.filter(|h| h.check().is_ok()) else { return Ok(None) };
            // The first table has to be one: its entries say where others are.
            let b = f.up_to(h.l1, (h.l1_count * 8).min(4096))?;
            let aligned = |e: &[u8]| h.version == 1 || (b64(e, 0) & PLACE) % (1 << h.cluster_bits) == 0;
            if !b.chunks_exact(8).all(aligned) {
                return Ok(None);
            }
            // The table and one block of it are all that is read for the end.
            let end = if h.counts.1 <= 65536 && h.cluster_bits <= 16 { h.end(&f)? } else { None };
            // Nothing fills up the last cluster.
            Ok(Some((h.version, end.map(|n| (n, n >= space.saturating_add(1 << h.cluster_bits))))))
        });
        match found {
            Err(Miss::Need) => {
                let mut ranges = input.windows.iter().map(|w| w.range).collect::<vec::Vec<_>>();
                if let pparse_sdk::pool::PReq::Bytes { ranges: more, .. } = reads.request(input, 1) {
                    ranges.extend(more);
                }
                Judged::Read(ranges.into_iter().map(|r| (1, r)).collect())
            }
            Err(Miss::Cut) | Ok(None) => no,
            Ok(Some((version, end))) => {
                let mut evidence = vec!["header", "tables"];
                let (length, how) = match end {
                    Some((n, cut)) => {
                        evidence.extend(cut.then_some("cut"));
                        (n.min(space), End::Claimed)
                    }
                    None => {
                        evidence.push("no-end");
                        (space, End::Open)
                    }
                };
                Judged::Is(Verdict::Candidate(Candidate { start: offset, length, end: how, checked: 72, part: false, evidence, variant: Some(if version == 1 { "qcow" } else { "qcow2" }) }))
            }
        }
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_head(input, 112, |b| Probe::Is(b.starts_with(MARK) && matches!(head::b32(b, 4), 1..=3)))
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

export_plugin!(pparse_plugin_v1_qcow2, Plug);
