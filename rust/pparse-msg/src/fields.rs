//! The fields step: where a node's value was read (spec/fields.md).

use crate::Span;
use alloc::vec::Vec;
use pparse_cbor::Value;

/// The most fields of one node, and the longest name of one in bytes.
pub const MOST_FIELDS: usize = 4096;
pub const LONGEST_NAME: usize = 200;

/// Some bytes, and what they gave.
#[derive(Clone, Debug, PartialEq)]
pub struct Field<'a> {
    pub name: &'a str,
    /// Where it is in the node's value; `None` for bytes that are in no value.
    pub path: Option<Vec<Value<'a>>>,
    pub span: Span,
}

impl<'a> Field<'a> {
    pub fn value(self) -> Value<'a> {
        let s = self.span;
        let path = self.path.map_or(Value::Null, Value::List);
        Value::List(alloc::vec![Value::Text(self.name), path, Value::Span { source: s.source, offset: s.offset, length: s.length }])
    }

    /// From a value of the right form. Whether the span and the path fit the node is for the host to see.
    pub fn read(v: &Value<'a>) -> Option<Field<'a>> {
        let Value::List(items) = v else { return None };
        let [Value::Text(name), path, Value::Span { source, offset, length }] = items.as_slice() else { return None };
        let path = match path {
            Value::Null => None,
            Value::List(p) if !p.is_empty() && p.iter().all(|x| matches!(x, Value::Text(_)) || matches!(x, Value::Int(i) if u64::try_from(*i).is_ok())) => Some(p.clone()),
            _ => return None,
        };
        let good = (1..=LONGEST_NAME).contains(&name.len()) && *length > 0;
        good.then(|| Field { name, path, span: Span { source: *source, offset: *offset, length: *length } })
    }
}

/// What a value has at a path: a key of a map (the first one of that name) or an item of a list.
pub fn at<'v, 'a>(mut v: &'v Value<'a>, path: &[Value]) -> Option<&'v Value<'a>> {
    for step in path {
        v = match (v, step) {
            (Value::Map(m), Value::Text(_)) => &m.iter().find(|(k, _)| k == step)?.1,
            (Value::List(l), Value::Int(i)) => l.get(usize::try_from(*i).ok()?)?,
            _ => return None,
        };
    }
    Some(v)
}

/// The node that is asked about.
#[derive(Clone, Debug)]
pub struct Asked<'a> {
    /// How far it is below the node whose parser made it; 0 for that one itself.
    pub depth: u64,
    pub kind: &'a str,
    pub span: Option<Span>,
    pub value: Value<'a>,
    /// What the plugin wrote down in the step before; empty in the first one.
    pub note: Vec<u64>,
}

impl<'a> Asked<'a> {
    pub fn state(&self) -> Value<'a> {
        let span = self.span.map_or(Value::Null, |s| Value::Span { source: s.source, offset: s.offset, length: s.length });
        let mut l = alloc::vec![Value::Text("fields"), Value::Int(self.depth.into()), Value::Text(self.kind), span, self.value.clone()];
        l.extend(self.note.iter().map(|n| Value::Int((*n).into())));
        Value::List(l)
    }

    pub fn read(v: &Value<'a>) -> Option<Asked<'a>> {
        let Value::List(items) = v else { return None };
        let [Value::Text("fields"), Value::Int(depth), Value::Text(kind), span, value, note @ ..] = items.as_slice() else { return None };
        let span = match span {
            Value::Null => None,
            Value::Span { source, offset, length } => Some(Span { source: *source, offset: *offset, length: *length }),
            _ => return None,
        };
        let note = note.iter().map(|n| if let Value::Int(i) = n { u64::try_from(*i).ok() } else { None }).collect::<Option<_>>()?;
        Some(Asked { depth: u64::try_from(*depth).ok()?, kind, span, value: value.clone(), note })
    }

    /// What the value has under a key.
    pub fn get(&self, key: &str) -> Option<&Value<'a>> {
        at(&self.value, &[Value::Text(key)])
    }

    pub fn int(&self, key: &str) -> Option<u64> {
        if let Some(Value::Int(i)) = self.get(key) { u64::try_from(*i).ok() } else { None }
    }

    /// The bytes of a text (valid or not) or of bytes.
    pub fn raw(&self, key: &str) -> Option<&[u8]> {
        raw(self.get(key)?)
    }

    /// The path of a key, if the value has it.
    pub fn path<'k>(&self, key: &'k str) -> Option<Vec<Value<'k>>> {
        self.get(key).map(|_| alloc::vec![Value::Text(key)])
    }

    /// The path of a key, if the value says this number there.
    pub fn same<'k>(&self, key: &'k str, n: u64) -> Option<Vec<Value<'k>>> {
        (self.int(key) == Some(n)).then(|| alloc::vec![Value::Text(key)])
    }

    /// The path of a key, if the value has these bytes there.
    pub fn same_raw<'k>(&self, key: &'k str, b: &[u8]) -> Option<Vec<Value<'k>>> {
        (self.raw(key) == Some(b)).then(|| alloc::vec![Value::Text(key)])
    }
}

pub fn raw<'v>(v: &'v Value) -> Option<&'v [u8]> {
    match v {
        Value::Text(s) => Some(s.as_bytes()),
        Value::EncodedText { raw, .. } => Some(raw),
        Value::Bytes(b) => Some(b),
        _ => None,
    }
}
