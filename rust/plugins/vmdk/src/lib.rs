//! The vmdk parser plugin: disks of VMware. Format notes: docs/formats/FORMAT-vmdk.md; what the nodes are called: spec/disks.md.
//!
//! The root is `{variant, type, version, size, grain_size, compression, cid, parent_cid, backing_file, state, part, extents}`. Its first child is an `entry` `{index: 0, size}` with the disk. If the disk is in other files, an area `extent`
//! `{index, type, access, size, file, offset, length}` follows for each of them, and at last comes a node `data` with the disk again, as the bytes of the root.
//! These files are given as `volumes`, in the order in which the descriptor names them, and behind them the image under it, with its own files.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod head;
mod image;
mod text;

use alloc::vec;
use head::{COWD, FOOT, Head, MARK, SECTOR, SESPARSE, is_foot};
use image::Vmdk;
use pparse_sdk::cbor::Value;
use pparse_sdk::disk::{Disk, GIVEN};
use pparse_sdk::msg::hunt::{Candidate, End, Number, Tag, Test, Verdict};
use pparse_sdk::msg::*;
use pparse_sdk::reads::{Miss, Reads};
use pparse_sdk::walk::{File, probe_head};
use pparse_sdk::{Judged, Mapping, Plugin, Probe, export_plugin};
use text::TITLE;

/// Tables that a judge reads to know the end.
const TABLES: u64 = 48;

#[derive(Default)]
struct Plug(Disk<Vmdk>);

/// What starts at `at`, or ends there with its second header.
fn found(f: &File, at: u64) -> Result<Option<Candidate<'static>>, Miss> {
    let Some(h) = Head::parse(f.up_to(at, SECTOR)?) else { return Ok(None) };
    let space = f.end() - at;
    let is = |start, length, end, part, evidence| Ok(Some(Candidate { start, length, end, checked: SECTOR, part, evidence, variant: None }));
    if !h.at_end && at >= SECTOR && is_foot(f.get(at - SECTOR, SECTOR)?) {
        // In front of the mark is the first table, whose place in the file is known.
        let start = (at - SECTOR).checked_sub((h.tables().saturating_mul(4)).next_multiple_of(SECTOR)).and_then(|n| n.checked_sub(h.first));
        let Some(start) = start else { return Ok(None) };
        let first = Head::parse(f.get(start, SECTOR)?).is_some_and(|s| s.at_end && (s.size, s.grain) == (h.size, h.grain));
        let last = f.up_to(at + SECTOR, SECTOR)?;
        return if first && last.len() as u64 == SECTOR && last.iter().all(|b| *b == 0) { is(start, at - SECTOR + FOOT - start, End::Exact, false, vec!["header", "footer"]) } else { Ok(None) };
    }
    if h.at_end {
        return is(at, space, End::Open, true, vec!["header", "no-end"]);
    }
    Ok(Some(match h.end(f, at, TABLES)? {
        Some(end) if end > space => Candidate { start: at, length: space, end: End::Claimed, checked: SECTOR, part: false, evidence: vec!["header", "tables", "cut"], variant: None },
        Some(end) => Candidate { start: at, length: end, end: End::Claimed, checked: SECTOR, part: false, evidence: vec!["header", "tables"], variant: None },
        None => Candidate { start: at, length: space, end: End::Open, checked: SECTOR, part: false, evidence: vec!["header", "no-end"], variant: None },
    }))
}

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "vmdk",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser, Role::Map],
            identification: Identification {
                extensions: vec![".vmdk"],
                magic: vec![(0, MARK), (0, TITLE), (0, COWD), (0, SESPARSE)],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![Claim { anchor: "*.vmdk", members: vec![("file", "*")], required: vec![], parts: None, tree: None, by_name: false, by_id: None }],
                container: Some(Container { enumerates: true, random_access: true }),
                mime: Some("application/x-vmdk"),
                tags: Some(vec![Tag::at("header", 0, MARK).required(4, Number::U32Le, Test::Range(1, 3))]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["dev+vmdk"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 256,
            takes: vec![GIVEN],
        }
    }

    const JUDGES: bool = true;

    /// The end is that of the last grain that the tables name, or that of the second header, from which the start is known, too.
    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        let span = input.span;
        let mut reads = Reads::default();
        reads.take(input, 1, span.offset + span.length);
        let f = File::new(&reads, span.offset, span.length);
        match found(&f, offset.saturating_sub(span.offset)) {
            Err(Miss::Need) => {
                let mut ranges = input.windows.iter().map(|w| w.range).collect::<vec::Vec<_>>();
                if let pparse_sdk::pool::PReq::Bytes { ranges: more, .. } = reads.request(input, 1) {
                    ranges.extend(more);
                }
                Judged::Read(ranges.into_iter().map(|r| (1, r)).collect())
            }
            Err(Miss::Cut) | Ok(None) => Judged::Is(Verdict::No),
            Ok(Some(c)) => Judged::Is(Verdict::Candidate(Candidate { start: c.start + span.offset, ..c })),
        }
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_head(input, SECTOR, |b| Probe::Is([TITLE, COWD, SESPARSE].iter().any(|m| b.starts_with(m)) || Head::parse(b).is_some()))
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

export_plugin!(pparse_plugin_v1_vmdk, Plug);
