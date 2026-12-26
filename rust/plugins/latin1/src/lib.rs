//! Bytes that were written as text: each character of the UTF-8 text is a byte, from 0 to 255 (`latin-1`). Pickles of protocol 2 have
//! the bytes of Python 3 this way, so the data of arrays in them too: `model.pdparams#ns+pickle:/weight/1/4/1/0#dat+latin1:/`.
//!
//! The plugin is the codec, and the parser that `dat+latin1` opens: the root has one `stream` child `{index, data_length}`, with a `data` leaf
//! whose span is the bytes. No file is recognized as such text.
#![cfg_attr(target_arch = "wasm32", no_std)]
#![deny(unsafe_code)]

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;
use pparse_codec::{Decoder, Next, Out, Progress, Reader, malformed, truncated};
use pparse_sdk::cbor::Value;
use pparse_sdk::codec::{Codec, Make, manifest};
use pparse_sdk::live::{Flow, Live, State};
use pparse_sdk::msg::*;
use pparse_sdk::pool::*;
use pparse_sdk::{Plugin, export_plugin};

/// Of input in one call.
const PIECE: usize = 1 << 18;
const R_DERIVE: u64 = 1;
const R_DERIVED: u64 = 2;

/// Every place between two characters is a place to go on from, so there is no state.
#[derive(Clone, Default)]
pub struct Latin1;

impl Decoder for Latin1 {
    fn decode(&mut self, data: &[u8], last: bool, out: &mut Out) -> Progress {
        let mut at = 0;
        while at < data.len().min(PIECE) {
            let plain = data[at..].iter().take(PIECE).take_while(|b| b.is_ascii()).count();
            out.extend(&data[at..at + plain]);
            at += plain;
            match data[at..] {
                [] => {}
                [a @ 0xc2..=0xc3, b @ 0x80..=0xbf, ..] => {
                    out.push(a << 6 | b & 0x3f);
                    at += 2;
                }
                [0xc2..=0xc3] if last => return Err(truncated("the text ends inside a character")),
                [0xc2..=0xc3] => return Ok((at, Next::More(2))),
                _ => return Err(malformed("the text has a character that is not a byte")),
            }
        }
        Ok((at, if last && at == data.len() { Next::Done } else { Next::Again }))
    }

    fn boundary(&self) -> bool {
        true
    }

    fn save(&self, _: &mut Vec<u8>) {}

    fn load(&mut self, _: &mut Reader) -> Option<()> {
        Some(())
    }
}

impl Make for Latin1 {
    fn make(params: &[(Value, Value)]) -> Result<Self, &'static str> {
        if params.is_empty() { Ok(Latin1) } else { Err("latin1 has no parameters") }
    }
}

/// The parser: it only asks.
#[derive(Default)]
struct St {
    source: Option<u64>,
}

impl State for St {
    fn decode(v: &Value, _: Span) -> Option<St> {
        if *v == Value::Null {
            return Some(St::default());
        }
        Some(St { source: StateReader::new(v, "t")?.u64()?.checked_sub(1) })
    }

    fn encode(&self, _: &mut Pool) -> PV {
        PV::List(vec![PV::Str("t"), PV::int(self.source.map_or(0, |n| n + 1))])
    }
}

#[derive(Default)]
pub struct Plugged {
    codec: Option<Codec<Latin1>>,
    live: Live<St>,
}

impl Plugin for Plugged {
    fn manifest() -> Manifest<'static> {
        Manifest { roles: vec![Role::Parser, Role::Codec], unipath_drivers: vec!["dat+latin1"], ..manifest("latin1", 1) }
    }

    fn new() -> Self {
        Plugged::default()
    }

    /// Only a codec has parameters.
    fn fixed(&mut self, value: &Value<'_>) -> Result<(), StepError<'static>> {
        if let Value::Map(_) = value {
            self.codec.insert(Codec::default()).fixed(value)?;
        }
        Ok(())
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        if let Some(codec) = &mut self.codec {
            return codec.step(input);
        }
        self.live.step(input, |cx, st| {
            let reply = |id: u64| input.replies.iter().find(|r| r.id == id).map(|r| &r.result);
            let Some(source) = st.source else {
                return match reply(R_DERIVE) {
                    None => {
                        let params = PV::map(vec![("name", PV::Str("latin1"))]);
                        Flow::Wait(vec![PReq::Derive { id: R_DERIVE, codec: "latin1", params, inputs: vec![input.span] }])
                    }
                    Some(ReplyResult::Source(s)) => {
                        st.source = Some(*s);
                        Flow::Again
                    }
                    Some(ReplyResult::Error(e)) if e.code == ErrorCode::Limit => Flow::Fail(ErrorCode::Limit, "the text is not decoded: it nests too deep"),
                    Some(_) => Flow::Fail(ErrorCode::Unsupported, "the text cannot be decoded"),
                };
            };
            let Some(r) = reply(R_DERIVED) else { return Flow::Wait(vec![PReq::Derived { id: R_DERIVED, source }]) };
            let ReplyResult::Derived { length, error, .. } = r else { return Flow::Fail(ErrorCode::Internal, "unexpected reply") };
            let value = PV::map(vec![("index", PV::int(0)), ("data_length", PV::int(*length))]);
            cx.ops.push(POp::Add { local: 0, parent: NodeTarget::SelfNode, kind: "stream", span: Some(input.span), value });
            let data = Span { source, offset: 0, length: *length };
            cx.ops.push(POp::Add { local: 1, parent: NodeTarget::Local(0), kind: "data", span: Some(data), value: PV::Null });
            match error {
                None => Flow::Done(input.span.length),
                Some(e) if e.code == ErrorCode::Truncated => Flow::Fail(ErrorCode::Truncated, "the text ends inside a character"),
                Some(e) if e.code == ErrorCode::Malformed => Flow::Fail(ErrorCode::Malformed, "the text has a character that is not a byte"),
                Some(_) => Flow::Fail(ErrorCode::Internal, "decoding the text failed"),
            }
        })
    }
}

export_plugin!(pparse_plugin_v1_latin1, Plugged);
