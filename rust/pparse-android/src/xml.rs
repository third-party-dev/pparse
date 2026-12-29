//! One chunk of binary XML after the other.

use alloc::vec::Vec;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::File;

use crate::{Chunk, NONE, Scalar, Strings, attribute};

pub const START_NAMESPACE: u64 = 0x100;
pub const END_NAMESPACE: u64 = 0x101;
pub const START: u64 = 0x102;
pub const END: u64 = 0x103;
pub const TEXT: u64 = 0x104;
pub const IDS: u64 = 0x180;

const ANDROID: &[u8] = b"http://schemas.android.com/apk/res/android";

/// What the elements refer to.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Context {
    pub strings: Strings,
    /// The numbers of the resources that the first texts are the names of.
    pub ids: Chunk,
}

pub struct Attribute {
    /// That of the resource, if it has one.
    pub id: Option<u64>,
    pub name: Vec<u8>,
    pub value: Scalar,
}

pub struct Element {
    pub name: Vec<u8>,
    pub attributes: Vec<Attribute>,
    /// Texts are missing, or attributes are not in the chunk.
    pub damaged: bool,
}

impl Context {
    /// Take a chunk that is no part of the tree; false if it is one.
    pub fn take(&mut self, f: &File, c: Chunk) -> Result<bool, Miss> {
        match c.kind {
            // Only the first counts.
            crate::POOL if self.strings == Strings::default() => self.strings = Strings::read(f, c)?,
            IDS if self.ids == Chunk::default() => self.ids = c,
            START_NAMESPACE..=TEXT => return Ok(false),
            _ => {}
        }
        Ok(true)
    }

    fn id(&self, f: &File, name: u64) -> Result<Option<u64>, Miss> {
        if name == NONE || self.ids.size == 0 { Ok(None) } else { Ok(self.ids.number(f, self.ids.head + 4 * name, 4)?.filter(|n| *n != 0)) }
    }

    /// The element that a chunk of the type [`START`] begins.
    pub fn element(&self, f: &File, c: Chunk) -> Result<Element, Miss> {
        let mut damaged = false;
        let mut text = |i: u64| -> Result<Vec<u8>, Miss> {
            let t = if i == NONE { Some(Vec::new()) } else { self.strings.get(f, i)? };
            damaged |= t.is_none();
            Ok(t.unwrap_or_default())
        };
        let n = |at, length| Ok(c.number(f, c.head + at, length)?.unwrap_or(0));
        let name = text(n(4, 4)?)?;
        let (start, size, count) = (n(8, 2)?, n(10, 2)?, n(12, 2)?);
        let mut attributes = Vec::new();
        let mut short = size < 20 && count > 0;
        for i in 0..if short { 0 } else { count } {
            let at = start + i * size;
            if c.head + at + 20 > c.size {
                short = true;
                break;
            }
            let (space, key) = (n(at, 4)?, n(at + 4, 4)?);
            let id = self.id(f, key)?;
            // The number is what Android goes by. The text can be empty, or say something else.
            let mut own = Vec::new();
            match id.and_then(attribute) {
                Some(name) => {
                    own.extend_from_slice(b"android:");
                    own.extend_from_slice(name.as_bytes());
                }
                None => {
                    if space != NONE {
                        let space = text(space)?;
                        own.extend_from_slice(if space == ANDROID { b"android" } else { &space });
                        own.push(b':');
                    }
                    own.extend(text(key)?);
                }
            }
            let value = Scalar::read(f, &self.strings, n(at + 15, 1)?, n(at + 16, 4)?)?;
            short |= value == Scalar::Lost;
            attributes.push(Attribute { id, name: own, value });
        }
        Ok(Element { name, attributes, damaged: damaged || short })
    }

    /// The text of a chunk of the type [`TEXT`].
    pub fn text(&self, f: &File, c: Chunk) -> Result<Option<Vec<u8>>, Miss> {
        match c.number(f, c.head, 4)? {
            Some(i) => self.strings.get(f, i),
            None => Ok(None),
        }
    }
}
