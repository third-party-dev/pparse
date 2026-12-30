//! The jffs2 parser plugin: the older file system of Linux for flash chips. Format notes: docs/formats/FORMAT-jffs2.md; what the nodes are called: spec/disks.md.
//!
//! The root is `{byte_order, erase_size, records, damaged}`. Its children are an `entry` for each name of a file, with its full path. Nothing on the chip says where anything is, so all of it is read first.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod node;
mod scan;
mod walk;

use alloc::vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::fs::Files;
use pparse_sdk::msg::hunt::{Candidate, End, Tag, Verdict};
use pparse_sdk::msg::*;
use pparse_sdk::walk::{File, judge_file, probe_head};
use pparse_sdk::{Judged, Plugin, Probe, export_plugin};
use node::{HEAD, Order, STARTS};
use scan::{Found, Scan};
use walk::Jffs2;

/// What a judge reads.
const NEAR: u64 = 200 << 10;
const FAR: u64 = 32 << 10;

#[derive(Default)]
struct Plug {
    files: Files<Jffs2>,
}

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "jffs2",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser, Role::Map],
            identification: Identification {
                extensions: vec![".jffs2"],
                magic: STARTS.iter().map(|(_, b)| (0, *b)).collect(),
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: true }),
                mime: None,
                // Every node can be the first one. The two bytes that all have are too few.
                tags: Some(STARTS.iter().map(|(name, b)| Tag::at(name, 0, b)).collect()),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+jffs2"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    const JUDGES: bool = true;

    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        let at = offset - input.span.offset;
        judge_file(input, |f: &File| {
            let f = f.from(at);
            let b = f.up_to(0, NEAR)?;
            let Some(order) = Order::of(b).filter(|o| o.header(b).is_some()) else { return Ok(Verdict::No) };
            let mut s = Scan::new(order);
            let (mut files, mut others) = (0, 0);
            s.window(b, 0, b.len() as u64 == f.end(), |x| match x {
                Found::Name(_) | Found::Inode(..) => files += 1,
                Found::Attribute(..) | Found::Of(..) | Found::Block => others += 1,
            });
            // Two headers with a right checksum, or a node whose contents have one, too.
            if files == 0 && others < 2 {
                return Ok(Verdict::No);
            }
            let mut evidence = if files > 0 { vec!["header", "checksum", "node"] } else { vec!["header", "checksum"] };
            // Of a small one, the end can be seen here: nothing that belongs to it comes in a long way behind it.
            let there = b.len() as u64;
            let (length, end) = if !s.cut && (there == f.end() || s.whole() + FAR <= there) { (s.whole(), End::Exact) } else { (f.end(), End::Open) };
            // A hunt between its files has to know that this may be a piece of it.
            evidence.push("anywhere");
            Ok(Verdict::Candidate(Candidate { start: offset, length, end, checked: s.end.min(length), part: false, evidence, variant: None }))
        })
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_head(input, HEAD as u64, |b| Probe::Is(Order::of(b).is_some_and(|o| o.header(b).is_some())))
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

export_plugin!(pparse_plugin_v1_jffs2, Plug);
