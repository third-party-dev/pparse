//! The nand parser plugin: a dump of a NAND chip that has the spare bytes of each page, too. Format notes: docs/formats/FORMAT-nand.md; what the nodes are called: spec/disks.md.
//!
//! The root is `{page_size, spare_size, pages}`. Its only child is an `entry` `{index, size}` with a child `data`: the pages without the spare bytes, as a mapped source. How large a page is, is found from the marks for bad blocks. A profile such as `nand-2048-64` says it.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::disk::Say;
use pparse_sdk::flash::{PAGES, spare};
use pparse_sdk::fs::{Files, Give, Loader, Node, Piece, Rows, Saver, Volume};
use pparse_sdk::msg::hunt::{Candidate, End, Tag, Verdict};
use pparse_sdk::msg::*;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, Stop, bad, judge_file, probe_file};
use pparse_sdk::{Judged, Plugin, Probe, export_plugin};

const NONE: &str = "no size of a page fits, so nobody knows where the spare bytes are";

/// What such a dump often begins with: what is read from a page is as it always is.
const STARTS: [(&str, &[u8]); 6] = [("ubi", b"UBI#\x01"), ("squashfs", b"hsqs"), ("uimage", b"\x27\x05\x19\x56"), ("fdt", b"\xd0\x0d\xfe\xed"), ("jffs2-le", b"\x85\x19"), ("jffs2-be", b"\x19\x85")];

const VIEWS: [&str; 13] = ["512-16", "2048-64", "2048-128", "4096-128", "4096-218", "4096-224", "4096-256", "8192-256", "8192-436", "8192-448", "8192-640", "8192-744", "16384-1280"];
const NAMES: [&str; 13] = [
    "nand-512-16", "nand-2048-64", "nand-2048-128", "nand-4096-128", "nand-4096-218", "nand-4096-224", "nand-4096-256", "nand-8192-256", "nand-8192-436", "nand-8192-448", "nand-8192-640", "nand-8192-744", "nand-16384-1280",
];

#[derive(Default)]
struct Nand {
    /// What the user said.
    view: Option<usize>,
    done: bool,
}

impl Volume for Nand {
    const ID: &'static str = "nand";
    const MESSAGES: &'static [&'static str] = &[NONE];
    const CUT: &'static str = "the dump ends inside of its first page";
    const PACKED: &'static str = "pages";
    const VIEWS: &'static [&'static str] = &VIEWS;

    fn new() -> Self {
        Nand::default()
    }
    fn view(&mut self, i: usize) {
        self.view = Some(i);
    }
    fn next(&mut self, f: &File) -> Result<Option<Vec<Give>>, Stop> {
        if self.done {
            return Ok(None);
        }
        let known = match self.view.and_then(|i| PAGES.get(i)) {
            Some(p) => Some(*p),
            None => spare(f)?,
        };
        let Some((page, spare)) = known else { return bad(NONE) };
        let step = page + spare;
        let pages = f.end() / step;
        if pages == 0 {
            return Err(Miss::Cut.into());
        }
        self.done = true;
        let mut out: Vec<_> = [("page_size", page), ("spare_size", spare), ("pages", pages)].map(|(k, n)| Give::Set(k, Say::Int(n))).into();
        let length = pages * page;
        out.push(Give::Node(Node { data: Some(vec![Piece::Rows(Rows { at: 0, step, take: page, length })]), ..Node::entry(vec![("index", Say::Int(0)), ("size", Say::Int(length))]) }));
        if f.end() > pages * step {
            out.push(Give::Node(Node::area("slack", pages * step, f.end() - pages * step)));
        }
        Ok(Some(out))
    }
    fn save(&self, to: &mut Saver) {
        to.ints(&[self.done.into()]);
    }
    fn load(from: &mut Loader) -> Option<Self> {
        let [done] = from.ints()?[..] else { return None };
        Some(Nand { view: None, done: done != 0 })
    }
}

#[derive(Default)]
struct Plug {
    files: Files<Nand>,
}

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "nand",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser, Role::Map],
            identification: Identification {
                extensions: vec![".nand"],
                magic: STARTS.iter().map(|(_, b)| (0, *b)).collect(),
                rank: Rank::Structure,
                supersedes: vec!["ubi", "squashfs", "uimage", "fdt", "jffs2"],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: true }),
                mime: None,
                // Between files, only a start that is rare enough is looked at.
                tags: Some(STARTS[..4].iter().map(|(name, b)| Tag::at(name, 0, b)).collect()),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: NAMES.iter().zip(VIEWS).map(|(name, view)| Profile {
                name,
                fixed: Value::Map(vec![(Value::Text("view"), Value::Text(view))]),
                bundle_file: None,
                identification: Identification { extensions: vec![], magic: vec![], rank: Rank::Extension, supersedes: vec![], load_policy: LoadPolicy::Full, claims: vec![], ..Default::default() },
            }).collect(),
            unipath_drivers: vec!["dev+nand"],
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
            let Some((page, more)) = spare(&f)? else { return Ok(Verdict::No) };
            let step = page + more;
            Ok(Verdict::Candidate(Candidate { start: offset, length: f.end() / step * step, end: End::Claimed, checked: step, part: false, evidence: vec!["pages"], variant: None }))
        })
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_file(input, |f| Ok(spare(f)?.is_some()))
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

export_plugin!(pparse_plugin_v1_nand, Plug);
