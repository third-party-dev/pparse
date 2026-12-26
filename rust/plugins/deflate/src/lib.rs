//! The deflate codec plugin (M3 stage 2): raw deflate (RFC 1951) or zlib (RFC 1950) over a derive input.
//!
//! * params (the fixed state): `{"format": "raw" | "zlib", "checkpoint": n, "name": text}`; `format` defaults to
//!   raw, `checkpoint` (default 1 MiB, 0 = never) is the output spacing of checkpoints, taken at block
//!   boundaries only.
//! * state: null at the start, then bytes `[version, in_next u64, out_since_checkpoint u64, inflater]`
//!   (the inflater with its 32 KiB window, see `pparse_deflate::Inflater::save`). `in_next` is the
//!   absolute input offset of the next byte to ask for.
//! * a step asks for up to 64 KiB of input, decodes up to 64 KiB of output, emits it, and keeps the
//!   decoder state. A checkpoint is the same state bytes, emitted with the data that ends at the
//!   boundary; resuming a pass from it gives that state with the span starting at `in_next`.
//! * the input ending before the stream does is `truncated`; the output so far stays (prefix
//!   preservation). Bad data is `malformed`.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;
use pparse_deflate::{Format, Inflater, Status as Z};
use pparse_sdk::cbor::Value;
use pparse_sdk::msg::*;
use pparse_sdk::{Plugin, export_plugin};

const IN_CHUNK: u64 = 1 << 16;
const OUT_CHUNK: usize = 1 << 16;
const DEFAULT_SPACING: u64 = 1 << 20;
const VERSION: u8 = 1;

pub struct Deflate {
    format: Format,
    spacing: u64,
    out: Vec<u8>,
    state: Vec<u8>,
    cp: Vec<u8>,
}

fn int(v: &Value) -> Option<u64> {
    match v {
        Value::Int(i) if *i >= 0 && *i <= u64::MAX as i128 => Some(*i as u64),
        _ => None,
    }
}

impl Deflate {
    fn failed(&mut self, state: Value<'static>, code: ErrorCode, message: &'static str) -> Output<'_> {
        let _ = state;
        let emit = self.emit_op(None);
        Output {
            live: false,
            state: Value::Bytes(&self.state),
            ops: emit.into_iter().collect(),
            requests: vec![],
            status: Status::Failed(StepError { code, message }),
        }
    }

    fn emit_op<'a>(&'a self, checkpoint: Option<(u64, &'a [u8])>) -> Option<Op<'a>> {
        if self.out.is_empty() && checkpoint.is_none() {
            return None;
        }
        Some(Op::Emit { data: &self.out, checkpoint: checkpoint.map(|(o, s)| (o, Value::Bytes(s))) })
    }
}

fn pack(in_next: u64, since: u64, inf: &Inflater) -> Vec<u8> {
    let mut v = vec![VERSION];
    v.extend_from_slice(&in_next.to_le_bytes());
    v.extend_from_slice(&since.to_le_bytes());
    inf.save(&mut v);
    v
}

fn unpack(b: &[u8]) -> Option<(u64, u64, Inflater)> {
    if b.len() < 17 || b[0] != VERSION {
        return None;
    }
    let a = u64::from_le_bytes(b[1..9].try_into().ok()?);
    let s = u64::from_le_bytes(b[9..17].try_into().ok()?);
    Some((a, s, Inflater::load(&b[17..])?))
}

impl Plugin for Deflate {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "deflate",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Codec],
            identification: Identification {
                extensions: vec![],
                magic: vec![],
                rank: Rank::Extension,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: None,
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec![],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        Deflate { format: Format::Raw, spacing: DEFAULT_SPACING, out: Vec::new(), state: Vec::new(), cp: Vec::new() }
    }

    fn fixed(&mut self, value: &Value<'_>) -> Result<(), StepError<'static>> {
        let bad = || StepError { code: ErrorCode::Unsupported, message: "deflate params must be a map with format and checkpoint" };
        match value {
            Value::Null => Ok(()),
            Value::Map(m) => {
                for (k, v) in m {
                    match (k, v) {
                        (Value::Text("format"), Value::Text("raw")) => self.format = Format::Raw,
                        (Value::Text("format"), Value::Text("zlib")) => self.format = Format::Zlib,
                        (Value::Text("checkpoint"), v) => self.spacing = int(v).ok_or_else(bad)?,
                        // Only the host reads `name` (the unipath element of the derived source).
                        (Value::Text("name"), Value::Text(_)) => {}
                        _ => return Err(bad()),
                    }
                }
                Ok(())
            }
            _ => Err(bad()),
        }
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.out.clear();
        let span = input.span;
        let span_end = span.offset + span.length;
        // The decoder: from the state, or a fresh one.
        let (mut in_next, mut since, mut inf) = match &input.state {
            Value::Null => (span.offset, 0, Inflater::new(self.format)),
            Value::Bytes(b) => match unpack(b) {
                Some(t) => t,
                None => {
                    self.state = Vec::new();
                    return self.failed(Value::Null, ErrorCode::Internal, "unknown state");
                }
            },
            _ => {
                self.state = Vec::new();
                return self.failed(Value::Null, ErrorCode::Internal, "unknown state");
            }
        };
        inf.set_stop_at_boundary(self.spacing > 0);
        let Some(w) = input.windows.first() else {
            // Ask for input; a wait keeps the state it was given.
            let length = IN_CHUNK.min(input.budget.bytes).min(span_end.saturating_sub(in_next)).max(1);
            let range = Range { source: span.source, offset: in_next, length };
            return Output {
                live: false,
                state: input.state.clone(),
                ops: vec![],
                requests: vec![Request::Bytes { id: 1, ranges: vec![range] }],
                status: Status::Wait,
            };
        };
        if w.range.offset != in_next {
            self.state = Vec::new();
            return self.failed(Value::Null, ErrorCode::Internal, "window is not at the next input offset");
        }
        let data = w.data;
        let short = (data.len() as u64) < w.range.length;
        let mut pos = 0usize;
        let mut buf = vec![0u8; OUT_CHUNK];
        let mut checkpoint = false;
        let status = loop {
            let room = OUT_CHUNK - self.out.len();
            if room == 0 {
                break Z::OutputFull;
            }
            let p = inf.inflate(&data[pos..], &mut buf[..room]);
            pos += p.consumed;
            self.out.extend_from_slice(&buf[..p.produced]);
            since += p.produced as u64;
            match p.status {
                Z::Boundary => {
                    if self.spacing > 0 && since >= self.spacing {
                        checkpoint = true;
                        break Z::Boundary;
                    }
                }
                Z::OutputFull if self.out.len() < OUT_CHUNK => {}
                s => break s,
            }
        };
        in_next += pos as u64;
        match status {
            Z::Done => {
                self.state = pack(in_next, since, &inf);
                let emit = self.emit_op(None);
                Output { live: false, state: Value::Bytes(&self.state), ops: emit.into_iter().collect(), requests: vec![], status: Status::Done(in_next - span.offset) }
            }
            Z::Failed(_) => {
                self.state = pack(in_next, since, &inf);
                let emit = self.emit_op(None);
                Output {
                    live: false,
                    state: Value::Bytes(&self.state),
                    ops: emit.into_iter().collect(),
                    requests: vec![],
                    status: Status::Failed(StepError { code: ErrorCode::Malformed, message: "invalid deflate data" }),
                }
            }
            Z::NeedInput if short && pos == data.len() => {
                self.state = pack(in_next, since, &inf);
                let emit = self.emit_op(None);
                Output {
                    live: false,
                    state: Value::Bytes(&self.state),
                    ops: emit.into_iter().collect(),
                    requests: vec![],
                    status: Status::Failed(StepError { code: ErrorCode::Truncated, message: "the input ends before the deflate stream does" }),
                }
            }
            _ => {
                if checkpoint {
                    since = 0;
                }
                self.state = pack(in_next, since, &inf);
                if checkpoint {
                    self.cp = self.state.clone();
                }
                let cp = if checkpoint { Some((in_next, &self.cp[..])) } else { None };
                let emit = self.emit_op(cp);
                Output { live: false, state: Value::Bytes(&self.state), ops: emit.into_iter().collect(), requests: vec![], status: Status::Again }
            }
        }
    }
}

export_plugin!(pparse_plugin_v1_deflate, Deflate);
