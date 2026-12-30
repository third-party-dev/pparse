//! The EROFS parser plugin: all layouts that Linux 6.18 reads. Format notes: docs/formats/FORMAT-erofs.md; what the nodes are called: spec/disks.md.
//!
//! The root is `{uuid, label, block_size, inodes, size, crtime, compression, features, devices}`. Its children are an `entry` for each name of a file, with its full path. What is packed, or in chunks, is a mapped source over
//! the disk: the index is read, and a cluster unpacked, where somebody reads the file.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod inode;
mod map;
mod sb;
mod walk;

use alloc::vec;
use inode::{Inode, Places};
use pparse_sdk::cbor::Value;
use pparse_sdk::fs::Files;
use pparse_sdk::msg::hunt::{Candidate, End, Number, Tag, Test, Verdict};
use pparse_sdk::msg::*;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, judge_file, probe_head};
use pparse_sdk::{Judged, Mapping, Plugin, Probe, export_plugin};
use sb::{LENGTH, MAGIC, PLACE, Sb, right};
use walk::Erofs;

#[derive(Default)]
struct Plug {
    files: Files<Erofs>,
}

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "erofs",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser, Role::Map],
            identification: Identification {
                extensions: vec![".erofs"],
                magic: vec![(PLACE, MAGIC)],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: true }),
                mime: None,
                // The size of a block, and that of a block of a directory.
                tags: Some(vec![Tag::at("superblock", PLACE, MAGIC).required(12, Number::U8, Test::Range(9, 16)).required(90, Number::U8, Test::Range(0, 0))]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+erofs"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            // The inode, the disk, the file with the parts of others, and the metabox.
            inputs: 4,
            takes: vec![],
        }
    }

    const JUDGES: bool = true;
    const MAPS: bool = true;

    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        let Some(at) = (offset - input.span.offset).checked_sub(PLACE) else { return Judged::Is(Verdict::No) };
        judge_file(input, |f: &File| {
            let f = f.from(at);
            let Some(sb) = Sb::parse(f.up_to(PLACE, LENGTH)?) else { return Ok(Verdict::No) };
            let mut evidence = vec!["superblock"];
            match sb.checked() {
                Some(n) if f.end() >= PLACE + n => {
                    if !right(f.get(PLACE, n)?) {
                        return Ok(Verdict::No);
                    }
                    evidence.push("checksum");
                }
                _ => {}
            }
            // The root is a directory, if it is on the disk itself.
            if sb.unknown() == 0 && sb.root >> 63 == 0 {
                match Inode::read(&Places { disk: &f, metabox: None, sb: &sb, prefixes: &[] }, sb.root) {
                    Err(Miss::Need) => return Err(Miss::Need),
                    Ok(Some(i)) if i.is(4) => evidence.push("root"),
                    Ok(_) => return Ok(Verdict::No),
                    Err(Miss::Cut) => {}
                }
            }
            if evidence.len() == 1 {
                return Ok(Verdict::No);
            }
            let cut = sb.size() > f.end();
            evidence.extend(cut.then_some("cut"));
            let (length, end) = if cut { (f.end(), End::Claimed) } else { (sb.size(), End::Exact) };
            Ok(Verdict::Candidate(Candidate { start: offset - PLACE, length, end, checked: PLACE + LENGTH, part: false, evidence, variant: None }))
        })
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_head(input, PLACE + LENGTH, |b| Probe::Is(b.get(PLACE as usize..).and_then(Sb::parse).is_some()))
    }

    fn new() -> Self {
        Plug::default()
    }

    fn fixed(&mut self, value: &Value<'_>) -> Result<(), StepError<'static>> {
        self.files.fixed(value);
        Ok(())
    }

    fn map<'a>(&'a mut self, offset: u64, length: u64, _note: &[u64], input: &'a Input<'a>) -> Mapping<'a> {
        self.files.map(offset, length, input)
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.files.step(input)
    }
}

export_plugin!(pparse_plugin_v1_erofs, Plug);
