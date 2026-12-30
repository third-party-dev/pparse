//! The flac parser plugin: FLAC in a file of its own. Format notes: docs/formats/FORMAT-flac.md.
//!
//! The root is `{rate, channels, bits, samples}`, and has a child `metadata` `{type}` for each block of metadata, and one `audio` `{frames, samples}` for all frames. No sound is unpacked.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod frame;

use alloc::vec;
use frame::{Frame, begins, frame};
use pparse_sdk::cbor::Value;
use pparse_sdk::live::State;
use pparse_sdk::msg::hunt::{Candidate, End, Tag, Verdict};
use pparse_sdk::msg::*;
use pparse_sdk::pool::*;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::*;
use pparse_sdk::{Judged, Plugin, Probe, export_plugin};

/// The signature and the first block, which has to be there and says what the sound is like.
const HEAD: u64 = 42;
/// What is looked at for a frame, first and at most, and what is read for it.
const SOME: u64 = 16 << 10;
const MOST: u64 = 3 << 20;
const AHEAD: u64 = 256 << 10;
const TYPES: [&str; 7] = ["streaminfo", "padding", "application", "seektable", "vorbis-comment", "cuesheet", "picture"];

const NOT_ONE: &str = "this is not a FLAC file";
const NO_FRAME: &str = "a frame is damaged, or does not begin where the last one ends";
const LONG: &str = "a frame is longer than 3 MiB";
const SUM: &str = "the checksum of a frame does not match";
const MORE: &str = "the frames have more samples than the file says";

/// What STREAMINFO says.
#[derive(Clone, Copy)]
struct Info {
    rate: u64,
    channels: u64,
    bits: u64,
    /// 0 is unknown.
    samples: u64,
}

impl Info {
    fn parse(b: &[u8]) -> Option<Info> {
        let b = b.get(..HEAD as usize)?;
        if &b[..4] != b"fLaC" || b[4] & 0x7f != 0 || b[5..8] != [0, 0, 34] {
            return None;
        }
        let n = u64::from_be_bytes([b[18], b[19], b[20], b[21], b[22], b[23], b[24], b[25]]);
        let i = Info { rate: n >> 44, channels: (n >> 41 & 7) + 1, bits: (n >> 36 & 31) + 1, samples: n & 0xf_ffff_ffff };
        // The largest block has 16 samples at least.
        (i.bits >= 4 && u16::from_be_bytes([b[10], b[11]]) >= 16).then_some(i)
    }
}

/// Before the first block, among the blocks, and among the frames.
#[derive(Default)]
struct St {
    phase: u64,
    at: u64,
    bits: u64,
    want: u64,
    /// Where the frames begin, how many there were, and their samples.
    audio: u64,
    frames: u64,
    samples: u64,
    /// Frames whose sum is wrong.
    wrong: u64,
}

impl State for St {
    fn decode(v: &Value, _: Span) -> Option<St> {
        if *v == Value::Null {
            return Some(St::default());
        }
        let mut r = StateReader::new(v, "flac")?;
        Some(St { phase: r.u64()?, at: r.u64()?, bits: r.u64()?, want: r.u64()?, audio: r.u64()?, frames: r.u64()?, samples: r.u64()?, wrong: r.u64()? })
    }
    fn encode(&self, _: &mut Pool) -> PV {
        let all = [self.phase, self.at, self.bits, self.want, self.audio, self.frames, self.samples, self.wrong];
        PV::List([PV::Str("flac")].into_iter().chain(all.map(PV::int)).collect())
    }
}

impl St {
    /// The frames are over, for this reason if there is one.
    fn end(&self, out: &mut Out, why: Option<(ErrorCode, &'static str)>) -> Result<bool, Stop> {
        if self.frames > 0 {
            let node = out.add(NodeTarget::SelfNode, "audio", Some((self.audio, self.at - self.audio)), PV::map(vec![("frames", PV::int(self.frames)), ("samples", PV::int(self.samples))]));
            if self.wrong > 0 {
                out.error(node, ErrorCode::Malformed, SUM);
            }
            if self.want > 0 && self.samples > self.want {
                out.error(node, ErrorCode::Malformed, MORE);
            }
        }
        why.map_or(Ok(true), |(code, message)| Err(Stop::Bad(code, message)))
    }

    fn frame(&mut self, f: &File, out: &mut Out) -> Result<bool, Stop> {
        if self.want == 0 && self.at == f.end() {
            return self.end(out, None);
        }
        // Some files have more than they say, so one more is looked for. What is there otherwise isn't of this file.
        let enough = self.want > 0 && self.samples >= self.want;
        let mut n = SOME;
        loop {
            let b = match f.near(self.at, n, AHEAD) {
                // Behind the end of the file is nothing, and what is there can be too short.
                Err(Miss::Cut) => f.up_to(self.at, n)?,
                b => b?,
            };
            match frame(b, self.bits) {
                Frame::Is(_, _, false) | Frame::No | Frame::Short if enough => return self.end(out, None),
                Frame::Is(length, samples, right) => {
                    self.at += length;
                    self.frames += 1;
                    self.samples += samples;
                    self.wrong += u64::from(!right);
                    return Ok(false);
                }
                // If nobody says how many there are, the file can go on with something else.
                Frame::No if self.want == 0 && self.frames > 0 => return self.end(out, None),
                Frame::No => return self.end(out, Some((ErrorCode::Malformed, NO_FRAME))),
                // There is no node for a part of the frames: with more of the file it would be another one.
                Frame::Short if (b.len() as u64) < n => return Err(Miss::Cut.into()),
                Frame::Short if n >= MOST => return self.end(out, Some((ErrorCode::Limit, LONG))),
                Frame::Short => n = (n * 4).min(MOST),
            }
        }
    }
}

impl Walk for St {
    const CUT: &'static str = "the file ends before the sound does";

    fn next(&mut self, f: &File, out: &mut Out) -> Result<bool, Stop> {
        match self.phase {
            0 => {
                let Some(i) = Info::parse(f.get(0, HEAD)?) else { return bad(NOT_ONE) };
                out.root(PV::map(vec![("rate", PV::int(i.rate)), ("channels", PV::int(i.channels)), ("bits", PV::int(i.bits)), ("samples", PV::int(i.samples))]));
                (self.phase, self.at, self.bits, self.want) = (1, 4, i.bits, i.samples);
            }
            1 => {
                let h = f.near(self.at, 4, 4096)?;
                let (last, kind) = (h[0] >> 7, h[0] & 0x7f);
                let length = u64::from(u32::from_be_bytes([0, h[1], h[2], h[3]]));
                f.has(self.at + 4, length)?;
                let kind = TYPES.get(usize::from(kind)).copied().unwrap_or("other");
                out.add(NodeTarget::SelfNode, "metadata", Some((self.at + 4, length)), PV::map(vec![("type", PV::Str(kind))]));
                self.at += 4 + length;
                if last == 1 {
                    (self.phase, self.audio) = (2, self.at);
                }
            }
            _ => return self.frame(f, out),
        }
        Ok(false)
    }

    fn length(&self, _: u64) -> u64 {
        self.at
    }
}

#[derive(Default)]
struct Plug {
    walker: Walker<St>,
}

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "flac",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![".flac"],
                magic: vec![(0, b"fLaC")],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: None,
                mime: Some("audio/flac"),
                // The head of the first block, which can be the only one.
                tags: Some(vec![Tag::at("streaminfo", 0, b"fLaC\0\0\0\x22"), Tag::at("only-streaminfo", 0, b"fLaC\x80\0\0\x22")]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+flac"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    const JUDGES: bool = true;

    /// The first block has to be right, and if it is the only one, a frame follows. Where the last frame ends is known when all of them were passed.
    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        let at = offset - input.span.offset;
        judge_file(input, |f| {
            let f = f.from(at);
            let b = f.up_to(0, HEAD + 16)?;
            let good = Info::parse(b).is_some() && (b[4] == 0 || b.len() as u64 <= HEAD || begins(&b[HEAD as usize..]));
            if !good {
                return Ok(Verdict::No);
            }
            Ok(Verdict::Candidate(Candidate { start: offset, length: f.end(), end: End::Open, checked: HEAD, part: false, evidence: vec!["header", "streaminfo"], variant: None }))
        })
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_head(input, HEAD, |b| Probe::Is(Info::parse(b).is_some()))
    }

    fn new() -> Self {
        Plug::default()
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.walker.step(input)
    }
}

export_plugin!(pparse_plugin_v1_flac, Plug);
