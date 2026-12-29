//! The fdt parser plugin: flattened device trees, and the images of U-Boot (FIT) that are made with them. Format notes: docs/formats/FORMAT-fdt.md; what the nodes are called: spec/disks.md.
//!
//! The root is `{version, size, boot_cpu, reserved, variant}`. Its children are flat, with full paths, in the order of the tree: `node` `{name}` and `property` `{name, text | cells | bytes}`, whose range is the value. In a FIT, each image is an `entry`
//! `{name, description, type, arch, os, compression, load, entry, size, hashes, unchecked, signatures}` behind its properties, with its data.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod tree;

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::fs::{Files, Volume};
use pparse_sdk::msg::hunt::{Candidate, End, Number, Tag, Test, Verdict};
use pparse_sdk::msg::*;
use pparse_sdk::reads::{Miss, Reads};
use pparse_sdk::walk::{File, Stop, probe_head};
use pparse_sdk::{Judged, Plugin, Probe, export_plugin};
use tree::{HEAD, Head, MARK, Tree};

/// A judge reads all of a tree if it isn't longer.
const WHOLE: u64 = 96 << 10;

#[derive(Default)]
struct Plug {
    files: Files<Tree>,
}

/// The end of the tree at the start of `f`, and whether all of it was read and is right. `None`: it is none.
fn end(f: &File) -> Result<Option<(u64, bool)>, Miss> {
    let h = match Head::parse(f.up_to(0, HEAD)?) {
        Ok(h) => h,
        Err(Stop::Miss(m)) => return Err(m),
        Err(Stop::Bad(..)) => return Ok(None),
    };
    // The first token is the root, which has no name.
    if tree::b32(f.up_to(h.tree, 8)?, 0) != 1 {
        return Ok((h.tree + 8 > f.end()).then_some((h.size, false)));
    }
    if h.size > WHOLE || h.size > f.end() {
        return Ok(Some((h.size, false)));
    }
    f.get(0, h.size)?;
    let mut t = Tree::new();
    loop {
        match t.next(f) {
            Ok(Some(_)) => {}
            // Cut can only be what is behind the tree.
            Ok(None) | Err(Stop::Miss(Miss::Cut)) => return Ok(Some((t.end(f.end()), true))),
            Err(Stop::Miss(m)) => return Err(m),
            Err(Stop::Bad(..)) => return Ok(None),
        }
    }
}

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "fdt",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![".dtb", ".dtbo", ".itb"],
                magic: vec![(0, MARK)],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: false }),
                mime: None,
                tags: Some(vec![Tag::at("header", 0, MARK).required(20, Number::U32Be, Test::Range(16, 17)).required(24, Number::U32Be, Test::Range(1, 17))]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+fdt", "ns+fit"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    const JUDGES: bool = true;

    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        let span = input.span;
        let space = (span.offset + span.length).saturating_sub(offset);
        let mut reads = Reads::default();
        reads.take(input, 1, span.offset + span.length);
        match end(&File::new(&reads, offset, space)) {
            Err(Miss::Need) => {
                let mut ranges = input.windows.iter().map(|w| w.range).collect::<Vec<_>>();
                if let pparse_sdk::pool::PReq::Bytes { ranges: more, .. } = reads.request(input, 1) {
                    ranges.extend(more);
                }
                Judged::Read(ranges.into_iter().map(|r| (1, r)).collect())
            }
            Err(Miss::Cut) | Ok(None) => Judged::Is(Verdict::No),
            Ok(Some((n, right))) => {
                let mut evidence = vec!["header"];
                evidence.extend(right.then_some("tree"));
                evidence.extend((n > space).then_some("cut"));
                let end = if right && n <= space { End::Exact } else { End::Claimed };
                Judged::Is(Verdict::Candidate(Candidate { start: offset, length: n.min(space), end, checked: HEAD, part: false, evidence, variant: None }))
            }
        }
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_head(input, HEAD, |b| Probe::Is(!matches!(Head::parse(b), Err(Stop::Bad(ErrorCode::Malformed, _)))))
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

export_plugin!(pparse_plugin_v1_fdt, Plug);
