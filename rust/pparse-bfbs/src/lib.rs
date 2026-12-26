//! Reads a reflection schema (`.bfbs`, a flatbuffer of `reflection.fbs`'s `Schema`) in place.
//!
//! Nothing is copied or allocated: every accessor reads the bytes on demand. Every read is bounds
//! checked and a bad offset gives an `Err` or `None`, never a panic. There is no recursion: objects and
//! enums refer to each other by index, which this crate only hands out, so hostile input cannot make
//! a walk loop or blow the stack. Vector lengths are checked against the buffer before they are used.
#![no_std]
#![forbid(unsafe_code)]

/// Why a buffer is not a usable schema.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// A read went past the end of the buffer or an offset was not aligned for its type.
    OutOfBounds,
    /// A required part of the schema is missing (the object or enum list).
    Missing,
    /// A string is not UTF-8.
    BadString,
}

type R<T> = Result<T, Error>;

#[derive(Clone, Copy)]
struct Buf<'a>(&'a [u8]);

impl<'a> Buf<'a> {
    fn bytes<const N: usize>(&self, at: usize) -> R<[u8; N]> {
        let end = at.checked_add(N).ok_or(Error::OutOfBounds)?;
        let s = self.0.get(at..end).ok_or(Error::OutOfBounds)?;
        let mut a = [0u8; N];
        a.copy_from_slice(s);
        Ok(a)
    }
    fn u8(&self, at: usize) -> R<u8> {
        self.0.get(at).copied().ok_or(Error::OutOfBounds)
    }
    fn u16(&self, at: usize) -> R<u16> {
        Ok(u16::from_le_bytes(self.bytes(at)?))
    }
    fn u32(&self, at: usize) -> R<u32> {
        Ok(u32::from_le_bytes(self.bytes(at)?))
    }
    fn i32(&self, at: usize) -> R<i32> {
        Ok(i32::from_le_bytes(self.bytes(at)?))
    }
    fn i64(&self, at: usize) -> R<i64> {
        Ok(i64::from_le_bytes(self.bytes(at)?))
    }
    fn f64(&self, at: usize) -> R<f64> {
        Ok(f64::from_le_bytes(self.bytes(at)?))
    }
    /// The position an offset stored at `at` points to (forward, relative to `at`).
    fn follow(&self, at: usize) -> R<usize> {
        let off = self.u32(at)? as usize;
        let to = at.checked_add(off).ok_or(Error::OutOfBounds)?;
        if to > self.0.len() {
            return Err(Error::OutOfBounds);
        }
        Ok(to)
    }
    fn string(&self, at: usize) -> R<&'a str> {
        let p = self.follow(at)?;
        let len = self.u32(p)? as usize;
        let start = p + 4;
        let end = start.checked_add(len).ok_or(Error::OutOfBounds)?;
        let s = self.0.get(start..end).ok_or(Error::OutOfBounds)?;
        core::str::from_utf8(s).map_err(|_| Error::BadString)
    }
}

/// A table: its position, and where its vtable is.
#[derive(Clone, Copy)]
struct Table<'a> {
    buf: Buf<'a>,
    pos: usize,
    vt: usize,
    vt_len: usize,
}

impl<'a> Table<'a> {
    fn at(buf: Buf<'a>, pos: usize) -> R<Table<'a>> {
        let so = buf.i32(pos)? as i64;
        let vt = (pos as i64).checked_sub(so).ok_or(Error::OutOfBounds)?;
        if vt < 0 {
            return Err(Error::OutOfBounds);
        }
        let vt = vt as usize;
        let vt_len = buf.u16(vt)? as usize;
        if vt_len < 4 || vt.checked_add(vt_len).is_none_or(|e| e > buf.0.len()) {
            return Err(Error::OutOfBounds);
        }
        Ok(Table { buf, pos, vt, vt_len })
    }
    /// The absolute position of field `slot`, or `None` when it is not stored (its default applies).
    fn field(&self, slot: usize) -> R<Option<usize>> {
        let o = 4 + 2 * slot;
        if o + 2 > self.vt_len {
            return Ok(None);
        }
        let off = self.buf.u16(self.vt + o)? as usize;
        if off == 0 {
            return Ok(None);
        }
        self.pos.checked_add(off).map(Some).ok_or(Error::OutOfBounds)
    }
    fn scalar_u8(&self, slot: usize, default: u8) -> R<u8> {
        match self.field(slot)? {
            Some(p) => self.buf.u8(p),
            None => Ok(default),
        }
    }
    fn scalar_u16(&self, slot: usize, default: u16) -> R<u16> {
        match self.field(slot)? {
            Some(p) => self.buf.u16(p),
            None => Ok(default),
        }
    }
    fn scalar_u32(&self, slot: usize, default: u32) -> R<u32> {
        match self.field(slot)? {
            Some(p) => self.buf.u32(p),
            None => Ok(default),
        }
    }
    fn scalar_i32(&self, slot: usize, default: i32) -> R<i32> {
        match self.field(slot)? {
            Some(p) => self.buf.i32(p),
            None => Ok(default),
        }
    }
    fn scalar_i64(&self, slot: usize, default: i64) -> R<i64> {
        match self.field(slot)? {
            Some(p) => self.buf.i64(p),
            None => Ok(default),
        }
    }
    fn scalar_f64(&self, slot: usize, default: f64) -> R<f64> {
        match self.field(slot)? {
            Some(p) => self.buf.f64(p),
            None => Ok(default),
        }
    }
    fn string(&self, slot: usize) -> R<Option<&'a str>> {
        match self.field(slot)? {
            Some(p) => self.buf.string(p).map(Some),
            None => Ok(None),
        }
    }
    fn table(&self, slot: usize) -> R<Option<Table<'a>>> {
        match self.field(slot)? {
            Some(p) => Table::at(self.buf, self.buf.follow(p)?).map(Some),
            None => Ok(None),
        }
    }
    fn vector(&self, slot: usize) -> R<Vector<'a>> {
        match self.field(slot)? {
            None => Ok(Vector { buf: self.buf, first: 0, len: 0 }),
            Some(p) => {
                let v = self.buf.follow(p)?;
                let len = self.buf.u32(v)? as usize;
                let first = v + 4;
                // Each element is at least 4 bytes (an offset), so a longer vector cannot fit.
                if len.checked_mul(4).and_then(|n| first.checked_add(n)).is_none_or(|e| e > self.buf.0.len()) {
                    return Err(Error::OutOfBounds);
                }
                Ok(Vector { buf: self.buf, first, len })
            }
        }
    }
}

/// A vector of offsets (to tables or strings).
#[derive(Clone, Copy)]
struct Vector<'a> {
    buf: Buf<'a>,
    first: usize,
    len: usize,
}

impl<'a> Vector<'a> {
    fn table(&self, i: usize) -> R<Table<'a>> {
        if i >= self.len {
            return Err(Error::OutOfBounds);
        }
        Table::at(self.buf, self.buf.follow(self.first + 4 * i)?)
    }
}

/// The scalar and composite kinds of `reflection.BaseType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BaseType {
    None,
    UType,
    Bool,
    Byte,
    UByte,
    Short,
    UShort,
    Int,
    UInt,
    Long,
    ULong,
    Float,
    Double,
    String,
    Vector,
    Obj,
    Union,
    Array,
    Vector64,
    /// A value this reader does not know (newer schema language).
    Other(u8),
}

impl BaseType {
    pub fn from_u8(v: u8) -> BaseType {
        match v {
            0 => BaseType::None,
            1 => BaseType::UType,
            2 => BaseType::Bool,
            3 => BaseType::Byte,
            4 => BaseType::UByte,
            5 => BaseType::Short,
            6 => BaseType::UShort,
            7 => BaseType::Int,
            8 => BaseType::UInt,
            9 => BaseType::Long,
            10 => BaseType::ULong,
            11 => BaseType::Float,
            12 => BaseType::Double,
            13 => BaseType::String,
            14 => BaseType::Vector,
            15 => BaseType::Obj,
            16 => BaseType::Union,
            17 => BaseType::Array,
            18 => BaseType::Vector64,
            n => BaseType::Other(n),
        }
    }
    /// The name flatc prints.
    pub fn name(self) -> &'static str {
        match self {
            BaseType::None => "None",
            BaseType::UType => "UType",
            BaseType::Bool => "Bool",
            BaseType::Byte => "Byte",
            BaseType::UByte => "UByte",
            BaseType::Short => "Short",
            BaseType::UShort => "UShort",
            BaseType::Int => "Int",
            BaseType::UInt => "UInt",
            BaseType::Long => "Long",
            BaseType::ULong => "ULong",
            BaseType::Float => "Float",
            BaseType::Double => "Double",
            BaseType::String => "String",
            BaseType::Vector => "Vector",
            BaseType::Obj => "Obj",
            BaseType::Union => "Union",
            BaseType::Array => "Array",
            BaseType::Vector64 => "Vector64",
            BaseType::Other(_) => "Other",
        }
    }
    /// The size in bytes of a scalar type, `None` for the others.
    pub fn scalar_size(self) -> Option<u8> {
        match self {
            BaseType::Bool | BaseType::Byte | BaseType::UByte | BaseType::UType => Some(1),
            BaseType::Short | BaseType::UShort => Some(2),
            BaseType::Int | BaseType::UInt | BaseType::Float => Some(4),
            BaseType::Long | BaseType::ULong | BaseType::Double => Some(8),
            _ => None,
        }
    }
}

/// `reflection.Type`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Type {
    pub base_type: BaseType,
    pub element: BaseType,
    /// Index into the objects (`Obj`) or enums (`Union`, or an integer derived from an enum); -1 if none.
    pub index: i32,
    pub fixed_length: u16,
    pub base_size: u32,
    pub element_size: u32,
}

impl Type {
    fn read(t: Table) -> R<Type> {
        Ok(Type {
            base_type: BaseType::from_u8(t.scalar_u8(0, 0)?),
            element: BaseType::from_u8(t.scalar_u8(1, 0)?),
            index: t.scalar_i32(2, -1)?,
            fixed_length: t.scalar_u16(3, 0)?,
            base_size: t.scalar_u32(4, 4)?,
            element_size: t.scalar_u32(5, 0)?,
        })
    }
}

/// A parsed `Schema`.
#[derive(Clone, Copy)]
pub struct Schema<'a> {
    buf: Buf<'a>,
    root: Table<'a>,
    objects: Vector<'a>,
    enums: Vector<'a>,
}

impl<'a> Schema<'a> {
    /// The file identifier of reflection schemas.
    pub const IDENT: &'static [u8; 4] = b"BFBS";

    /// Opens a schema. Only the root and the two lists are checked here; the rest is checked as it is read.
    pub fn parse(data: &'a [u8]) -> Result<Schema<'a>, Error> {
        let buf = Buf(data);
        let root = Table::at(buf, buf.u32(0)? as usize)?;
        let objects = root.vector(0)?;
        let enums = root.vector(1)?;
        if root.field(0)?.is_none() || root.field(1)?.is_none() {
            return Err(Error::Missing);
        }
        Ok(Schema { buf, root, objects, enums })
    }
    /// Whether the buffer carries the `BFBS` identifier (a schema without it still parses).
    pub fn has_ident(data: &[u8]) -> bool {
        data.get(4..8) == Some(&Self::IDENT[..])
    }
    pub fn object_count(&self) -> usize {
        self.objects.len
    }
    pub fn enum_count(&self) -> usize {
        self.enums.len
    }
    pub fn object(&self, i: usize) -> Result<Object<'a>, Error> {
        Ok(Object { t: self.objects.table(i)? })
    }
    pub fn enum_(&self, i: usize) -> Result<Enum<'a>, Error> {
        Ok(Enum { t: self.enums.table(i)? })
    }
    pub fn objects(&self) -> impl Iterator<Item = Result<Object<'a>, Error>> + '_ {
        (0..self.objects.len).map(|i| self.object(i))
    }
    pub fn enums(&self) -> impl Iterator<Item = Result<Enum<'a>, Error>> + '_ {
        (0..self.enums.len).map(|i| self.enum_(i))
    }
    /// The object with this exact name (objects are sorted by name; this is a binary search).
    pub fn object_by_name(&self, name: &str) -> Result<Option<(usize, Object<'a>)>, Error> {
        let (mut lo, mut hi) = (0, self.objects.len);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let o = self.object(mid)?;
            match o.name()?.as_bytes().cmp(name.as_bytes()) {
                core::cmp::Ordering::Equal => return Ok(Some((mid, o))),
                core::cmp::Ordering::Less => lo = mid + 1,
                core::cmp::Ordering::Greater => hi = mid,
            }
        }
        Ok(None)
    }
    /// The identifier of the files. flatc writes an empty one for a schema that has none.
    pub fn file_ident(&self) -> Result<Option<&'a str>, Error> {
        Ok(self.root.string(2)?.filter(|s| !s.is_empty()))
    }
    pub fn file_ext(&self) -> Result<Option<&'a str>, Error> {
        self.root.string(3)
    }
    /// The root table's object.
    pub fn root_table(&self) -> Result<Option<Object<'a>>, Error> {
        Ok(self.root.table(4)?.map(|t| Object { t }))
    }
    /// The bit set of `AdvancedFeatures` the schema uses.
    pub fn advanced_features(&self) -> Result<u64, Error> {
        Ok(self.root.scalar_i64(6, 0)? as u64)
    }
    pub fn len(&self) -> usize {
        self.buf.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.buf.0.is_empty()
    }
}

/// `reflection.Object`: a table or a struct.
#[derive(Clone, Copy)]
pub struct Object<'a> {
    t: Table<'a>,
}

impl<'a> Object<'a> {
    pub fn name(&self) -> Result<&'a str, Error> {
        self.t.string(0)?.ok_or(Error::Missing)
    }
    pub fn field_count(&self) -> Result<usize, Error> {
        Ok(self.t.vector(1)?.len)
    }
    /// Fields in the schema's order (sorted by name).
    pub fn field(&self, i: usize) -> Result<Field<'a>, Error> {
        Ok(Field { t: self.t.vector(1)?.table(i)? })
    }
    pub fn fields(&self) -> impl Iterator<Item = Result<Field<'a>, Error>> + '_ {
        let n = self.t.vector(1).map(|v| v.len).unwrap_or(0);
        (0..n).map(|i| self.field(i))
    }
    pub fn is_struct(&self) -> Result<bool, Error> {
        Ok(self.t.scalar_u8(2, 0)? != 0)
    }
    pub fn minalign(&self) -> Result<i32, Error> {
        self.t.scalar_i32(3, 0)
    }
    pub fn bytesize(&self) -> Result<i32, Error> {
        self.t.scalar_i32(4, 0)
    }
    pub fn declaration_file(&self) -> Result<Option<&'a str>, Error> {
        self.t.string(7)
    }
}

/// `reflection.Field`.
#[derive(Clone, Copy)]
pub struct Field<'a> {
    t: Table<'a>,
}

impl<'a> Field<'a> {
    pub fn name(&self) -> Result<&'a str, Error> {
        self.t.string(0)?.ok_or(Error::Missing)
    }
    pub fn type_(&self) -> Result<Type, Error> {
        Type::read(self.t.table(1)?.ok_or(Error::Missing)?)
    }
    pub fn id(&self) -> Result<u16, Error> {
        self.t.scalar_u16(2, 0)
    }
    /// The vtable offset (tables) or byte offset (structs).
    pub fn offset(&self) -> Result<u16, Error> {
        self.t.scalar_u16(3, 0)
    }
    pub fn default_integer(&self) -> Result<i64, Error> {
        self.t.scalar_i64(4, 0)
    }
    pub fn default_real(&self) -> Result<f64, Error> {
        self.t.scalar_f64(5, 0.0)
    }
    pub fn deprecated(&self) -> Result<bool, Error> {
        Ok(self.t.scalar_u8(6, 0)? != 0)
    }
    pub fn required(&self) -> Result<bool, Error> {
        Ok(self.t.scalar_u8(7, 0)? != 0)
    }
    pub fn key(&self) -> Result<bool, Error> {
        Ok(self.t.scalar_u8(8, 0)? != 0)
    }
    pub fn optional(&self) -> Result<bool, Error> {
        Ok(self.t.scalar_u8(11, 0)? != 0)
    }
    pub fn padding(&self) -> Result<u16, Error> {
        self.t.scalar_u16(12, 0)
    }
    pub fn offset64(&self) -> Result<bool, Error> {
        Ok(self.t.scalar_u8(13, 0)? != 0)
    }
}

/// `reflection.Enum` (also a union).
#[derive(Clone, Copy)]
pub struct Enum<'a> {
    t: Table<'a>,
}

impl<'a> Enum<'a> {
    pub fn name(&self) -> Result<&'a str, Error> {
        self.t.string(0)?.ok_or(Error::Missing)
    }
    pub fn value_count(&self) -> Result<usize, Error> {
        Ok(self.t.vector(1)?.len)
    }
    pub fn value(&self, i: usize) -> Result<EnumVal<'a>, Error> {
        Ok(EnumVal { t: self.t.vector(1)?.table(i)? })
    }
    pub fn values(&self) -> impl Iterator<Item = Result<EnumVal<'a>, Error>> + '_ {
        let n = self.t.vector(1).map(|v| v.len).unwrap_or(0);
        (0..n).map(|i| self.value(i))
    }
    pub fn is_union(&self) -> Result<bool, Error> {
        Ok(self.t.scalar_u8(2, 0)? != 0)
    }
    pub fn underlying_type(&self) -> Result<Type, Error> {
        Type::read(self.t.table(3)?.ok_or(Error::Missing)?)
    }
}

/// `reflection.EnumVal`.
#[derive(Clone, Copy)]
pub struct EnumVal<'a> {
    t: Table<'a>,
}

impl<'a> EnumVal<'a> {
    pub fn name(&self) -> Result<&'a str, Error> {
        self.t.string(0)?.ok_or(Error::Missing)
    }
    pub fn value(&self) -> Result<i64, Error> {
        self.t.scalar_i64(1, 0)
    }
    /// For a union: the type of this member.
    pub fn union_type(&self) -> Result<Option<Type>, Error> {
        match self.t.table(3)? {
            Some(t) => Type::read(t).map(Some),
            None => Ok(None),
        }
    }
}
