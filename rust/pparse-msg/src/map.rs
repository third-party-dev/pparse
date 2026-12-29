//! The map step: where the bytes of a mapped source are (spec/step-contract.md, "Maps").

use crate::{ErrorCode, Span, StepError};
use alloc::vec::Vec;
use pparse_cbor::Value;

/// The most pieces of one answer, and the furthest that a piece goes into what a codec makes.
pub const MOST_PIECES: usize = 4096;
pub const MOST_DECODED: u64 = 16 << 20;

/// Some bytes that lie side by side in a mapped source.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece<'a> {
    pub length: u64,
    pub from: From<'a>,
}

/// Where they come from.
#[derive(Clone, Debug, PartialEq)]
pub enum From<'a> {
    /// These of an input.
    Span(Span),
    /// One value over and over.
    Fill(u8),
    /// What a codec makes of a span of an input, without the first `skip` bytes.
    Codec { codec: &'a str, params: Value<'a>, span: Span, skip: u64 },
    /// They are not there.
    Missing(StepError<'a>),
}

fn number(v: &Value) -> Option<u64> {
    if let Value::Int(i) = v { u64::try_from(*i).ok() } else { None }
}

fn span(v: &Value) -> Option<Span> {
    if let Value::Span { source, offset, length } = v { Some(Span { source: *source, offset: *offset, length: *length }) } else { None }
}

fn span_value(s: Span) -> Value<'static> {
    Value::Span { source: s.source, offset: s.offset, length: s.length }
}

impl<'a> Piece<'a> {
    pub fn value(self) -> Value<'a> {
        let int = |n: u64| Value::Int(n.into());
        let from = match self.from {
            From::Span(s) => alloc::vec![Value::Text("span"), span_value(s)],
            From::Fill(b) => alloc::vec![Value::Text("fill"), int(b.into())],
            From::Codec { codec, params, span, skip } => alloc::vec![Value::Text("codec"), Value::Text(codec), params, span_value(span), int(skip)],
            From::Missing(e) => alloc::vec![Value::Text("missing"), Value::List(alloc::vec![Value::Text(e.code.name()), Value::Text(e.message)])],
        };
        Value::List(alloc::vec![int(self.length), Value::List(from)])
    }

    /// From a value of the right form. Whether a span is in an input is for the host to see.
    pub fn read(v: &Value<'a>) -> Option<Piece<'a>> {
        let Value::List(items) = v else { return None };
        let [length, Value::List(from)] = items.as_slice() else { return None };
        let length = number(length).filter(|n| *n > 0)?;
        let from = match from.as_slice() {
            [Value::Text("span"), s] => From::Span(span(s).filter(|s| s.length == length)?),
            [Value::Text("fill"), b] => From::Fill(u8::try_from(number(b)?).ok()?),
            [Value::Text("codec"), Value::Text(codec), params, s, skip] => {
                let skip = number(skip).filter(|n| n.checked_add(length).is_some_and(|n| n <= MOST_DECODED))?;
                From::Codec { codec, params: params.clone(), span: span(s)?, skip }
            }
            [Value::Text("missing"), Value::List(e)] => {
                let [Value::Text(code), Value::Text(message)] = e.as_slice() else { return None };
                From::Missing(StepError { code: ErrorCode::from_name(code)?, message })
            }
            _ => return None,
        };
        Some(Piece { length, from })
    }
}

/// The first state of a question: which bytes.
pub fn asked(offset: u64, length: u64) -> Value<'static> {
    Value::List(alloc::vec![Value::Text("map"), Value::Int(offset.into()), Value::Int(length.into())])
}

/// The offset and the length of a question, and what the plugin wrote down in the steps before.
pub fn question(v: &Value) -> Option<(u64, u64, Vec<u64>)> {
    let Value::List(items) = v else { return None };
    let [Value::Text("map"), offset, length, note @ ..] = items.as_slice() else { return None };
    Some((number(offset)?, number(length)?, note.iter().map(number).collect::<Option<_>>()?))
}

/// The length of the source that a `derive` with these params makes, if it is a mapped one.
pub fn length(params: &Value) -> Option<u64> {
    let Value::Map(m) = params else { return None };
    number(&m.iter().find(|(k, _)| *k == Value::Text("map"))?.1)
}
