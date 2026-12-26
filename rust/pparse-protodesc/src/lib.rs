//! Reads a protobuf schema: a serialized `FileDescriptorSet`, as `protoc --include_imports
//! --descriptor_set_out` writes it.
//!
//! The set may also say which message a file of the format holds, in a field that `descriptor.proto` does not
//! have ([`ROOT_FIELD`]: the full name, `.onnx.ModelProto`). Protobuf readers skip it, so the file stays an
//! ordinary descriptor set.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub mod wire;

use wire::{Fields, Item};

/// The field of the set that names the root message.
pub const ROOT_FIELD: u32 = wire::MAX_FIELD as u32;
/// Messages in messages.
const MAX_NESTING: usize = 32;

/// Why bytes are not a usable schema.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Not protobuf.
    Wire,
    /// A name is not UTF-8.
    Text,
    /// A field has a type `descriptor.proto` does not have.
    Type,
    /// A field or the root names a message the set does not have.
    Missing,
    Nesting,
}

/// The type of a field, with the numbers of `FieldDescriptorProto.Type`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Type {
    Double = 1,
    Float,
    Int64,
    Uint64,
    Int32,
    Fixed64,
    Fixed32,
    Bool,
    String,
    Group,
    Message,
    Bytes,
    Uint32,
    Enum,
    Sfixed32,
    Sfixed64,
    Sint32,
    Sint64,
}

impl Type {
    pub fn from_number(n: u64) -> Option<Type> {
        use Type::*;
        const ALL: [Type; 18] =
            [Double, Float, Int64, Uint64, Int32, Fixed64, Fixed32, Bool, String, Group, Message, Bytes, Uint32, Enum, Sfixed32, Sfixed64, Sint32, Sint64];
        ALL.get(usize::try_from(n).ok()?.checked_sub(1)?).copied()
    }

    /// The wire type a single value of it has.
    pub fn wire(self) -> u8 {
        match self {
            Type::Double | Type::Fixed64 | Type::Sfixed64 => wire::I64,
            Type::Float | Type::Fixed32 | Type::Sfixed32 => wire::I32,
            Type::String | Type::Bytes | Type::Message => wire::LEN,
            Type::Group => wire::SGROUP,
            _ => wire::VARINT,
        }
    }

    /// Numbers, booleans and enums: what a repeated field may pack.
    pub fn packs(self) -> bool {
        !matches!(self.wire(), wire::LEN | wire::SGROUP)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    pub number: u32,
    pub kind: Type,
    pub repeated: bool,
    /// The schema asks for the packed form. Readers accept both.
    pub packed: bool,
    /// The position in [`Message::oneofs`].
    pub oneof: Option<u32>,
    /// The full name of its message or enum type.
    pub type_name: String,
    /// The position of its message type in [`Schema::messages`].
    pub message: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Message {
    /// The full name: `.package.Outer.Inner`.
    pub name: String,
    /// By number.
    pub fields: Vec<Field>,
    pub oneofs: Vec<String>,
    /// It is the `{key, value}` of a map field.
    pub map_entry: bool,
}

impl Message {
    pub fn field(&self, number: u32) -> Option<&Field> {
        self.fields.binary_search_by_key(&number, |f| f.number).ok().map(|i| &self.fields[i])
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Enum {
    pub name: String,
    pub values: Vec<(String, i32)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Schema {
    pub messages: Vec<Message>,
    pub enums: Vec<Enum>,
    /// The message a file holds, if the set says so.
    pub root: Option<usize>,
}

fn text(b: &[u8]) -> Result<&str, Error> {
    core::str::from_utf8(b).map_err(|_| Error::Text)
}

fn join(prefix: &str, name: &str) -> String {
    let mut s = String::from(prefix);
    s.push('.');
    s.push_str(name);
    s
}

/// The field of `data` with this number that holds bytes; the last one.
fn bytes_field(data: &[u8], number: u32) -> Result<&[u8], Error> {
    let mut found = &[][..];
    for f in Fields::new(data) {
        if let (n, Item::Bytes(b)) = f? {
            if n == number {
                found = b;
            }
        }
    }
    Ok(found)
}

impl Schema {
    pub fn parse(set: &[u8]) -> Result<Schema, Error> {
        let mut s = Schema::default();
        let mut root = None;
        for f in Fields::new(set) {
            match f? {
                (1, Item::Bytes(file)) => s.file(file)?,
                (ROOT_FIELD, Item::Bytes(b)) => root = Some(text(b)?),
                _ => {}
            }
        }
        let by_name: BTreeMap<String, usize> = s.messages.iter().enumerate().map(|(i, m)| (m.name.clone(), i)).collect();
        for m in &mut s.messages {
            for f in m.fields.iter_mut().filter(|f| matches!(f.kind, Type::Message | Type::Group)) {
                f.message = Some(*by_name.get(&f.type_name).ok_or(Error::Missing)?);
            }
        }
        s.root = match root {
            Some(name) => Some(*by_name.get(name).ok_or(Error::Missing)?),
            None => None,
        };
        Ok(s)
    }

    pub fn message(&self, name: &str) -> Option<&Message> {
        self.messages.iter().find(|m| m.name == name)
    }

    /// A `FileDescriptorProto`.
    fn file(&mut self, data: &[u8]) -> Result<(), Error> {
        let package = text(bytes_field(data, 2)?)?;
        let prefix = if package.is_empty() { String::new() } else { join("", package) };
        // Without a syntax a file is proto2; later ones pack by default.
        let packs = !matches!(bytes_field(data, 12)?, b"" | b"proto2");
        for f in Fields::new(data) {
            match f? {
                (4, Item::Bytes(m)) => self.message_type(m, &prefix, packs, 0)?,
                (5, Item::Bytes(e)) => self.enum_type(e, &prefix)?,
                _ => {}
            }
        }
        Ok(())
    }

    /// A `DescriptorProto`.
    fn message_type(&mut self, data: &[u8], prefix: &str, packs: bool, depth: usize) -> Result<(), Error> {
        if depth == MAX_NESTING {
            return Err(Error::Nesting);
        }
        let mut m = Message { name: join(prefix, text(bytes_field(data, 1)?)?), ..Message::default() };
        let at = self.messages.len();
        self.messages.push(Message::default());
        for f in Fields::new(data) {
            match f? {
                (2, Item::Bytes(b)) => m.fields.push(field(b, packs)?),
                (3, Item::Bytes(b)) => self.message_type(b, &m.name, packs, depth + 1)?,
                (4, Item::Bytes(b)) => self.enum_type(b, &m.name)?,
                (7, Item::Bytes(options)) => {
                    for o in Fields::new(options) {
                        if let (7, Item::Varint(v)) = o? {
                            m.map_entry = v != 0;
                        }
                    }
                }
                (8, Item::Bytes(b)) => m.oneofs.push(text(bytes_field(b, 1)?)?.to_string()),
                _ => {}
            }
        }
        m.fields.sort_by_key(|f| f.number);
        self.messages[at] = m;
        Ok(())
    }

    /// An `EnumDescriptorProto`.
    fn enum_type(&mut self, data: &[u8], prefix: &str) -> Result<(), Error> {
        let mut e = Enum { name: join(prefix, text(bytes_field(data, 1)?)?), values: Vec::new() };
        for f in Fields::new(data) {
            if let (2, Item::Bytes(b)) = f? {
                let mut number = 0;
                for v in Fields::new(b) {
                    if let (2, Item::Varint(n)) = v? {
                        number = n as i32;
                    }
                }
                e.values.push((text(bytes_field(b, 1)?)?.to_string(), number));
            }
        }
        self.enums.push(e);
        Ok(())
    }
}

/// A `FieldDescriptorProto`.
fn field(data: &[u8], packs: bool) -> Result<Field, Error> {
    let (mut number, mut label, mut kind, mut oneof, mut packed) = (0, 0, 0, None, None);
    for f in Fields::new(data) {
        match f? {
            (3, Item::Varint(n)) => number = u32::try_from(n).map_err(|_| Error::Wire)?,
            (4, Item::Varint(n)) => label = n,
            (5, Item::Varint(n)) => kind = n,
            (9, Item::Varint(n)) => oneof = Some(n as u32),
            (8, Item::Bytes(options)) => {
                for o in Fields::new(options) {
                    if let (2, Item::Varint(v)) = o? {
                        packed = Some(v != 0);
                    }
                }
            }
            _ => {}
        }
    }
    let kind = Type::from_number(kind).ok_or(Error::Type)?;
    let repeated = label == 3;
    Ok(Field {
        name: text(bytes_field(data, 1)?)?.to_string(),
        number,
        kind,
        repeated,
        packed: repeated && kind.packs() && packed.unwrap_or(packs),
        oneof,
        type_name: text(bytes_field(data, 6)?)?.to_string(),
        message: None,
    })
}
