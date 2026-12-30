//! The yaffs2 parser plugin: YAFFS2 and YAFFS, file systems for NAND chips. Format notes: docs/formats/FORMAT-yaffs2.md; what the nodes are called: spec/disks.md.
//!
//! The root is `{variant, byte_order, page_size, spare_size, tags, pages, damaged}`. Its children are an `entry` for each name of a file, with its full path. To whom a page belongs is only in its spare bytes: without them, there are the names and nothing else.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod tags;
mod walk;

use alloc::vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::fs::Files;
use pparse_sdk::msg::hunt::{Candidate, End, Tag, Verdict};
use pparse_sdk::msg::*;
use pparse_sdk::walk::{File, judge_file, probe_file};
use pparse_sdk::{Judged, Plugin, Probe, export_plugin};
use tags::shape;
use walk::Yaffs;

/// A header of something in the root directory: its kind, the number of the root, and a sum that nobody uses.
const STARTS: [(&str, &[u8]); 6] = [
    ("file-le", b"\x01\0\0\0\x01\0\0\0\xff\xff"),
    ("link-le", b"\x02\0\0\0\x01\0\0\0\xff\xff"),
    ("folder-le", b"\x03\0\0\0\x01\0\0\0\xff\xff"),
    ("file-be", b"\0\0\0\x01\0\0\0\x01\xff\xff"),
    ("link-be", b"\0\0\0\x02\0\0\0\x01\xff\xff"),
    ("folder-be", b"\0\0\0\x03\0\0\0\x01\xff\xff"),
];

#[derive(Default)]
struct Plug {
    files: Files<Yaffs>,
}

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "yaffs2",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser, Role::Map],
            identification: Identification {
                extensions: vec![".yaffs2", ".yaffs"],
                magic: STARTS.iter().map(|(_, b)| (0, *b)).collect(),
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: true }),
                mime: None,
                tags: Some(STARTS.iter().map(|(name, b)| Tag::at(name, 0, b)).collect()),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+yaffs2"],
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
            let Some(s) = shape(&f)? else { return Ok(Verdict::No) };
            // Every header in it can begin like all of it.
            let evidence = vec!["header", if s.spare > 0 { "tags" } else { "pages" }, "anywhere"];
            Ok(Verdict::Candidate(Candidate { start: offset, length: f.end(), end: End::Open, checked: s.step(), part: false, evidence, variant: s.old().then_some("yaffs1".into()) }))
        })
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_file(input, |f| Ok(shape(f)?.is_some()))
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

export_plugin!(pparse_plugin_v1_yaffs2, Plug);
