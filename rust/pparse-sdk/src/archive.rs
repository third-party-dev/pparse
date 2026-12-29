//! What parsers of archives do with each member: see what it is, check its crc32, and add its nodes.

use crate::live::{Cx, Flow};
use crate::pool::{POp, PReq, PV};
use alloc::vec::Vec;
use pparse_cbor::Value;
use pparse_msg::*;

const R_IDENT: u64 = 1 << 32;
const R_DIGEST: u64 = R_IDENT + 1;

/// The fixed state `{verify: bool, identify: bool}`: whether the bytes of the members are read. Both are true if it is null.
pub struct Opts {
    pub verify: bool,
    pub identify: bool,
}

impl Default for Opts {
    fn default() -> Self {
        Opts { verify: true, identify: true }
    }
}

impl Opts {
    pub fn set(&mut self, value: &Value) {
        let Value::Map(pairs) = value else { return };
        for (k, v) in pairs {
            match (k, v) {
                (Value::Text("verify"), Value::Bool(b)) => self.verify = *b,
                (Value::Text("identify"), Value::Bool(b)) => self.identify = *b,
                _ => {}
            }
        }
    }
}

pub struct Member<'m> {
    pub name: &'m [u8],
    /// What else its node says.
    pub value: Vec<(&'static str, PV)>,
    pub data: Option<Span>,
    pub crc32: Option<u32>,
    /// Why there is no data, or not all of it.
    pub error: Option<(ErrorCode, &'static str)>,
}

/// Add the `entry` node of a member, which is number `index`, with its `data` and what that is. `Some` if something has to be
/// waited for first; then call it again with the same member. Both requests are made at once, so the data is decoded once.
pub fn member(cx: &mut Cx, input: &Input, opts: &Opts, index: u64, m: Member) -> Option<Flow> {
    let mut asks = Vec::new();
    if let Some(d) = m.data.filter(|d| d.length > 0) {
        let range = Range { source: d.source, offset: d.offset, length: d.length };
        if opts.identify {
            asks.push(PReq::Identify { id: R_IDENT, name: cx.pool.file_name(m.name), range });
        }
        if opts.verify && m.crc32.is_some() && m.error.is_none() {
            asks.push(PReq::Digest { id: R_DIGEST, algorithm: Algorithm::Crc32, range });
        }
    }
    if !asks.is_empty() && !input.replies.iter().any(|r| r.id == R_IDENT || r.id == R_DIGEST) {
        return Some(Flow::Wait(asks));
    }
    let entry = cx.ops.len() as u64;
    let mut value = m.value;
    value.insert(0, ("name", cx.pool.text(m.name)));
    cx.ops.push(POp::Add { local: entry, parent: NodeTarget::SelfNode, kind: "entry", span: None, value: PV::map(value) });
    cx.ops.push(POp::Set { node: NodeTarget::SelfNode, path: alloc::vec![PV::Str("entries")], value: PV::int(index + 1) });
    let me = NodeTarget::Local(entry);
    if let Some(span) = m.data {
        let local = cx.ops.len() as u64;
        cx.ops.push(POp::Add { local, parent: me, kind: "data", span: Some(span), value: PV::Null });
        if let Some((parser, fixed)) = cx.pool.identified(input, R_IDENT) {
            let parent = NodeTarget::Local(local);
            cx.ops.push(POp::Thunk { local: local + 1, parent, parser, fixed, init: PV::Null, span, required: false, kind: None });
        }
    }
    let wrong = input.replies.iter().find(|r| r.id == R_DIGEST).and_then(|r| match &r.result {
        ReplyResult::Digest(d) if m.crc32.is_some_and(|c| c.to_be_bytes() == **d) => None,
        ReplyResult::Digest(_) => Some("the crc32 of the data does not match"),
        _ => Some("the data cannot be decoded to its end"),
    });
    if let Some((code, message)) = m.error.or(wrong.map(|w| (ErrorCode::Malformed, w))) {
        cx.ops.push(POp::Error { node: me, code, message });
    }
    None
}
