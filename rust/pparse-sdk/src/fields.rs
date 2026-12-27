//! For the fields step (spec/fields.md): the fields of a record that was read.

use alloc::vec::Vec;
use pparse_cbor::Value;
use pparse_msg::fields::{Asked, Field};
use pparse_msg::{Input, Range, Span};

/// The bytes of a record, where they are, and its fields so far. A field that the record is too short for is left out.
pub struct Record<'r, 'a> {
    pub asked: &'r Asked<'a>,
    pub source: u64,
    pub at: u64,
    pub data: &'r [u8],
    pub out: Vec<Field<'a>>,
}

impl<'r, 'a> Record<'r, 'a> {
    pub fn new(asked: &'r Asked<'a>, range: Range, data: &'r [u8]) -> Self {
        Record { asked, source: range.source, at: range.offset, data, out: Vec::new() }
    }

    /// Another record of the same node; the fields go on.
    pub fn go_on(self, range: Range, data: &'r [u8]) -> Self {
        Record { source: range.source, at: range.offset, data, ..self }
    }

    pub fn bytes(&self, from: usize, len: usize) -> Option<&'r [u8]> {
        self.data.get(from..from.checked_add(len)?)
    }

    /// `len` bytes at `from`, with their path in the value.
    pub fn put(&mut self, name: &'a str, from: usize, len: usize, path: Option<Vec<Value<'a>>>) {
        if len > 0 && self.bytes(from, len).is_some() {
            self.out.push(Field { name, path, span: Span { source: self.source, offset: self.at + from as u64, length: len as u64 } });
        }
    }

    /// What is in no value.
    pub fn plain(&mut self, name: &'a str, from: usize, len: usize) {
        self.put(name, from, len, None);
    }

    /// A little-endian number. It has the path of `key` if the value says the same.
    pub fn number(&mut self, name: &'a str, key: &'a str, from: usize, len: usize) {
        let n = self.bytes(from, len).map(little);
        self.put(name, from, len, n.and_then(|n| self.asked.same(key, n)));
    }

    /// A text or bytes, in the same way.
    pub fn raw(&mut self, name: &'a str, key: &'a str, from: usize, len: usize) {
        let path = self.bytes(from, len).and_then(|b| self.asked.same_raw(key, b));
        self.put(name, from, len, path);
    }
}

/// A little-endian number of up to 8 bytes.
pub fn little(b: &[u8]) -> u64 {
    b.iter().take(8).rev().fold(0, |n, x| n << 8 | u64::from(*x))
}

/// What was read for a request.
pub fn window<'b>(input: &'b Input, id: u64) -> Option<(Range, &'b [u8])> {
    input.windows.iter().find(|w| w.request == id).map(|w| (w.range, w.data))
}

/// A range of `length` bytes from `offset` on, as much of it as lies in the span; `None` if it doesn't begin there.
pub fn within(span: Span, offset: u64, length: u64) -> Option<Range> {
    let end = span.offset + span.length;
    (offset >= span.offset && offset < end && length > 0).then(|| Range { source: span.source, offset, length: length.min(end - offset) })
}
