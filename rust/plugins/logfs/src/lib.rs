//! The logfs parser plugin: only the superblock of LogFS, which was in Linux from 2.6.34 to 4.9. Nobody knows an image to compare a parser with: docs/formats/FORMAT-logfs.md.
//!
//! The root is `{block_size, segment_size, size}`, with an error that says that the files aren't read.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::disk::Say;
use pparse_sdk::fs::{Files, Give, Loader, Saver, Volume};
use pparse_sdk::msg::hunt::{Candidate, End, Tag, Verdict};
use pparse_sdk::msg::*;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, Stop, bad, judge_file, probe_head};
use pparse_sdk::{Judged, Plugin, Probe, export_plugin};

const MARK: &[u8] = b"\x7a\x3a\x8e\x5c\xb9\xd5\xbf\x67";
const LENGTH: u64 = 256;
const NO_SB: &str = "there is no superblock of LogFS";
const NOT_READ: &str = "the files of LogFS are not read";

/// The logarithms of a segment and of a block, and the size.
#[derive(Clone, Copy, Debug)]
struct Sb {
    segment: u32,
    block: u32,
    size: u64,
}

impl Sb {
    fn parse(b: &[u8]) -> Option<Sb> {
        let n = |at: usize| u64::from_be_bytes(*b[at..].first_chunk::<8>().unwrap_or(&[0; 8]));
        let head = b.len() as u64 >= LENGTH && b[4..7] == [0, 0, 1] && &b[24..32] == MARK && b[42..48] == [0; 6];
        let s = head.then(|| Sb { segment: b[39].into(), block: b[40].into(), size: n(48) })?;
        ((9..=16).contains(&s.block) && (s.block..=32).contains(&s.segment) && s.size >= 1 << s.segment).then_some(s)
    }
}

#[derive(Default)]
struct LogFs {
    sb: Option<Sb>,
}

impl Volume for LogFs {
    const ID: &'static str = "logfs";
    const MESSAGES: &'static [&'static str] = &[NO_SB, NOT_READ];
    const CUT: &'static str = "the disk ends before the file system does";

    fn new() -> Self {
        LogFs::default()
    }
    fn used(&self, whole: u64) -> u64 {
        self.sb.map_or(whole, |s| s.size)
    }
    fn next(&mut self, f: &File) -> Result<Option<Vec<Give>>, Stop> {
        if self.sb.is_some() {
            return Ok(None);
        }
        let b = match f.get(0, LENGTH) {
            Err(Miss::Cut) => return Err(Miss::Cut.into()),
            b => b?,
        };
        let Some(s) = Sb::parse(b) else { return bad(NO_SB) };
        self.sb = Some(s);
        let mut out: Vec<_> = [("block_size", 1 << s.block), ("segment_size", 1 << s.segment), ("size", s.size)].map(|(k, n)| Give::Set(k, Say::Int(n))).into();
        if s.size > f.end() {
            out.push(Give::Error(ErrorCode::Truncated, Self::CUT));
        }
        out.push(Give::Error(ErrorCode::Unsupported, NOT_READ));
        Ok(Some(out))
    }
    fn save(&self, to: &mut Saver) {
        to.ints(&self.sb.map_or([0; 3], |s| [s.segment.into(), s.block.into(), s.size]));
    }
    fn load(from: &mut Loader) -> Option<Self> {
        let [segment, block, size] = from.ints()?[..] else { return None };
        Some(LogFs { sb: (block > 0).then_some(Sb { segment: segment as u32, block: block as u32, size }) })
    }
}

#[derive(Default)]
struct Plug {
    files: Files<LogFs>,
}

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "logfs",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser, Role::Map],
            identification: Identification {
                extensions: vec![],
                magic: vec![(24, MARK)],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: true }),
                mime: None,
                tags: Some(vec![Tag::at("superblock", 24, MARK)]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+logfs"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    const JUDGES: bool = true;

    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        let Some(at) = (offset - input.span.offset).checked_sub(24) else { return Judged::Is(Verdict::No) };
        let offset = offset - 24;
        judge_file(input, |f: &File| {
            let f = f.from(at);
            let Some(sb) = Sb::parse(f.up_to(0, LENGTH)?) else { return Ok(Verdict::No) };
            let cut = sb.size > f.end();
            let evidence = if cut { vec!["superblock", "cut"] } else { vec!["superblock"] };
            Ok(Verdict::Candidate(Candidate { start: offset, length: sb.size.min(f.end()), end: End::Claimed, checked: LENGTH, part: false, evidence, variant: None }))
        })
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_head(input, LENGTH, |b| Probe::Is(Sb::parse(b).is_some()))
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

export_plugin!(pparse_plugin_v1_logfs, Plug);
