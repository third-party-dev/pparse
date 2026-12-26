//! Attributes and types: decoding them, and showing them as values and in the notation of MLIR.
//! The numbers are those of BuiltinDialectBytecode.td in LLVM, and of VhloBytecode.cpp in StableHLO.

use crate::tables::{Entry, R, Tables};
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::msg::Span;
use pparse_sdk::pool::{PV, Pool};

const MOST_DEPTH: u32 = 16;
/// How many entries are visited to show one, and for all of a file: an entry can be used many times by another, and that again.
const MOST_VISITS: u32 = 1000;
pub const ALL_VISITS: u64 = 8 << 20;
/// The numbers of a tensor or array that is not longer are shown.
const SHOWN: u64 = 64;

#[derive(Clone, Copy, PartialEq)]
pub enum Scalar {
    /// Whether it is said to be signed (1) or unsigned (2), and how many bits.
    Int(u64, u64),
    Named(&'static str),
}

const FLOATS: [&str; 13] = ["tf32", "f8E5M2", "f8E4M3", "f8E4M3FN", "f8E5M2FNUZ", "f8E4M3FNUZ", "f8E4M3B11FNUZ", "f8E3M4", "f4E2M1FN", "f6E2M3FN", "f6E3M2FN", "f8E8M0FNU", "token"];

impl Scalar {
    pub fn text(self, out: &mut Vec<u8>) {
        match self {
            Scalar::Int(sign, width) => {
                out.extend_from_slice([b"i" as &[u8], b"si", b"ui"][sign.min(2) as usize]);
                number(out, width as i64);
            }
            Scalar::Named(s) => out.extend_from_slice(s.as_bytes()),
        }
    }

    fn width(self) -> Option<u64> {
        Some(match self {
            Scalar::Int(_, n) => n,
            Scalar::Named(s) => match s {
                "index" | "f64" => 64,
                "f32" => 32,
                "f16" | "bf16" => 16,
                "tf32" => 19,
                "f80" => 80,
                "f128" => 128,
                s if s.starts_with("f8") => 8,
                s if s.starts_with("f6") => 6,
                s if s.starts_with("f4") => 4,
                _ => return None,
            },
        })
    }

    /// The bytes of an element of a tensor: an integer has as many as it needs, and there are floats about which nothing is known.
    fn bytes(self) -> Option<u64> {
        match self {
            Scalar::Int(_, n) => Some(n.div_ceil(8)),
            Scalar::Named("index") => Some(8),
            Scalar::Named(s) if s.starts_with("f8") || matches!(s, "f16" | "bf16" | "f32" | "f64") => self.width().map(|n| n / 8),
            _ => None,
        }
    }

    fn dtype(self) -> Option<&'static str> {
        Some(match self {
            Scalar::Int(_, 1) => "BOOL",
            Scalar::Int(0 | 1, 8) => "I8",
            Scalar::Int(0 | 1, 16) => "I16",
            Scalar::Int(0 | 1, 32) => "I32",
            Scalar::Int(0 | 1, 64) => "I64",
            Scalar::Int(_, 8) => "U8",
            Scalar::Int(_, 16) => "U16",
            Scalar::Int(_, 32) => "U32",
            Scalar::Int(_, 64) => "U64",
            Scalar::Named("index") => "I64",
            Scalar::Named("f16") => "F16",
            Scalar::Named("bf16") => "BF16",
            Scalar::Named("f32") => "F32",
            Scalar::Named("f64") => "F64",
            Scalar::Named("f8E4M3FN") => "F8_E4M3",
            Scalar::Named("f8E5M2") => "F8_E5M2",
            Scalar::Named("f8E4M3FNUZ") => "F8_E4M3FNUZ",
            Scalar::Named("f8E5M2FNUZ") => "F8_E5M2FNUZ",
            Scalar::Named("f8E8M0FNU") => "F8_E8M0",
            _ => return None,
        })
    }
}

pub enum Type<'a> {
    Scalar(Scalar),
    Complex(u64),
    Function(Vec<u64>, Vec<u64>),
    /// `tensor`, `vector` or `memref`.
    Shaped(&'static str, Vec<i64>, u64),
    Unranked(&'static str, u64),
    Several(&'static str, Vec<u64>),
    /// A quantized type: how it is stored, what it stands for, the scales, and the dimension of these.
    Quantized { stored: u64, real: u64, scales: Vec<u64>, zeros: Vec<i64>, axis: Option<u64> },
    Text(&'a [u8]),
}

pub enum Attr<'a> {
    Text(&'a [u8]),
    List(Vec<u64>),
    Map(Vec<(u64, u64)>),
    String(u64),
    Symbol(Vec<u64>),
    Type(u64),
    Unit,
    Bool(bool),
    Int(i128),
    /// The type, and the bits.
    Float(u64, u128),
    /// One of the names of an enumeration.
    Name(&'static str),
    File(u64, Vec<u64>),
    Named(u64, u64),
    /// Locations, of which the first says most.
    Fused(Vec<u64>),
    Nowhere,
    /// `dense`, `array`, or `vhlo`: the type, how many elements an array has, where the data is in the entry, and its length.
    Data { source: &'static str, of: u64, count: Option<u64>, at: u64, length: u64 },
    Resource(u64, u64),
    Strings(u64, bool, Vec<u64>),
    Sparse(u64, u64, u64),
    /// Fields that have a name.
    Fields(Vec<(&'static str, Field)>),
}

pub enum Field {
    Int(i64),
    Ints(Vec<i64>),
    Double(u64),
    Attr(u64),
}

const ENUMS: [(u64, &[&str]); 9] = [
    (3, &["EQ", "NE", "GE", "GT", "LE", "LT"]),
    (4, &["NOTYPE", "FLOAT", "TOTALORDER", "SIGNED", "UNSIGNED", "WEAKORDER"]),
    (5, &["API_VERSION_UNSPECIFIED", "API_VERSION_ORIGINAL", "API_VERSION_STATUS_RETURNING", "API_VERSION_STATUS_RETURNING_UNIFIED", "API_VERSION_TYPED_FFI"]),
    (7, &["FFT", "IFFT", "RFFT", "IRFFT"]),
    (11, &["DEFAULT", "HIGH", "HIGHEST"]),
    (12, &["DEFAULT", "THREE_FRY", "PHILOX"]),
    (13, &["", "UNIFORM", "NORMAL"]),
    (16, &["TRANSPOSE_INVALID", "NO_TRANSPOSE", "TRANSPOSE", "ADJOINT"]),
    (19, &["DEFAULT", "HIGHEST", "TOLERANCE"]),
];

/// The scalar types of VHLO by their numbers.
fn vhlo_scalar(code: u64) -> Option<Scalar> {
    Some(match code {
        0 => Scalar::Int(0, 1),
        2 => Scalar::Named("bf16"),
        3 => Scalar::Named("f16"),
        4 => Scalar::Named("f32"),
        5 => Scalar::Named("f64"),
        6 => Scalar::Named("f8E4M3FN"),
        7 => Scalar::Named("f8E5M2"),
        9 => Scalar::Named("index"),
        10 => Scalar::Int(0, 4),
        11..=14 => Scalar::Int(0, 8 << (code - 11)),
        15 => Scalar::Int(2, 4),
        16..=19 => Scalar::Int(2, 8 << (code - 16)),
        22 => Scalar::Named("token"),
        26 => Scalar::Named("witness"),
        27 => Scalar::Named("f8E4M3FNUZ"),
        28 => Scalar::Named("f8E5M2FNUZ"),
        29 => Scalar::Named("f8E4M3B11FNUZ"),
        31 => Scalar::Int(0, 2),
        32 => Scalar::Int(2, 2),
        33 => Scalar::Named("none"),
        34 => Scalar::Named("tf32"),
        35 => Scalar::Named("f8E4M3"),
        36 => Scalar::Named("f8E3M4"),
        37 => Scalar::Named("f4E2M1FN"),
        38 => Scalar::Named("f6E2M3FN"),
        39 => Scalar::Named("f6E3M2FN"),
        40 => Scalar::Named("f8E8M0FNU"),
        43 => Scalar::Named("f8E5M3FNU"),
        _ => return None,
    })
}

/// An integer of a known width: a byte, a number, or several words, the lowest first.
fn wide(r: &mut R, width: u64) -> Option<u128> {
    if width <= 8 {
        return r.byte().map(u128::from);
    }
    if width <= 64 {
        return r.svarint().map(|n| n as u64 as u128 & (u128::MAX >> (128 - width)));
    }
    let words = r.numbers()?;
    // Numbers with a sign, as `svarint` has them.
    let word = |n: u64| (n >> 1) ^ (n & 1).wrapping_neg();
    (words.len() <= 2).then(|| words.iter().rev().fold(0, |n, w| n << 64 | u128::from(word(*w))))
}

/// Why an entry has no value.
pub enum No {
    /// Its form is not known.
    Opaque,
    Damaged,
}

impl Tables {
    pub fn entry<'a>(&'a self, list: &'a [Entry], i: u64) -> Option<&'a Entry> {
        list.get(usize::try_from(i).ok()?)
    }

    pub fn attr(&self, i: u64) -> Result<Attr<'_>, No> {
        let e = self.entry(&self.attrs, i).ok_or(No::Damaged)?;
        let head = self.head(e);
        if !e.custom {
            return Ok(Attr::Text(head.strip_suffix(b"\0").unwrap_or(head)));
        }
        let mut r = R::new(head);
        let a = match self.dialect(e.dialect) {
            b"builtin" => self.builtin_attr(&mut r)?,
            b"vhlo" => self.vhlo_attr(&mut r)?,
            _ => return Err(No::Opaque),
        };
        // The data of a tensor may not be in memory, but it has to end where the entry does.
        let end = if let Attr::Data { at, length, .. } = &a { at.checked_add(*length) } else { Some(r.at as u64) };
        if end == Some(e.size) { Ok(a) } else { Err(No::Damaged) }
    }

    fn width(&self, of: u64) -> Option<u64> {
        if let Ok(Type::Scalar(s)) = self.ty(of) { s.width().filter(|n| (1..=128).contains(n)) } else { None }
    }

    /// The integer with its sign.
    fn int(&self, r: &mut R) -> Option<Attr<'static>> {
        let of = r.varint()?;
        let width = self.width(of)?;
        let n = wide(r, width)?;
        let unsigned = matches!(self.ty(of), Ok(Type::Scalar(Scalar::Int(2, _))));
        let shift = 128 - width as u32;
        Some(match width {
            1 => Attr::Bool(n & 1 == 1),
            _ if unsigned && n <= i128::MAX as u128 => Attr::Int(n as i128),
            _ => Attr::Int(((n << shift) as i128) >> shift),
        })
    }

    fn float(&self, r: &mut R) -> Option<Attr<'static>> {
        let of = r.varint()?;
        Some(Attr::Float(of, wide(r, self.width(of)?)?))
    }

    fn data(r: &mut R, source: &'static str, counted: bool) -> Option<Attr<'static>> {
        let of = r.varint()?;
        let count = if counted { Some(r.varint()?) } else { None };
        let length = r.varint()?;
        Some(Attr::Data { source, of, count, at: r.at as u64, length })
    }

    fn builtin_attr(&self, r: &mut R) -> Result<Attr<'static>, No> {
        let code = r.varint().ok_or(No::Damaged)?;
        let a = match code {
            0 => r.numbers().map(Attr::List),
            1 => r.count(2).and_then(|n| (0..n).map(|_| Some((r.varint()?, r.varint()?))).collect::<Option<_>>()).map(Attr::Map),
            2 => r.varint().map(Attr::String),
            3 => r.varint().and_then(|s| r.varint().map(|_| Attr::String(s))),
            4 => r.varint().map(|n| Attr::Symbol(vec![n])),
            5 => r.varint().and_then(|n| Some([vec![n], r.numbers()?].concat())).map(Attr::Symbol),
            6 => r.varint().map(Attr::Type),
            7 => Some(Attr::Unit),
            8 => self.int(r),
            9 => self.float(r),
            10 => r.varint().and_then(|callee| Some(Attr::Fused(vec![callee, r.varint()?]))),
            11 => r.varint().and_then(|f| Some(Attr::File(f, vec![r.varint()?, r.varint()?]))),
            12 => r.numbers().map(Attr::Fused),
            13 => r.numbers().and_then(|n| r.varint().map(|_| Attr::Fused(n))),
            14 => r.varint().and_then(|n| Some(Attr::Named(n, r.varint()?))),
            15 => Some(Attr::Nowhere),
            16 => r.varint().and_then(|t| Some(Attr::Resource(t, r.varint()?))),
            17 => Self::data(r, "array", true),
            18 => Self::data(r, "dense", false),
            19 => (|| {
                let (t, splat) = (r.varint()?, r.varint()? != 0);
                let mut names = Vec::new();
                while r.left() > 0 {
                    names.push(r.varint()?);
                }
                Some(Attr::Strings(t, splat, names))
            })(),
            20 => (|| Some(Attr::Sparse(r.varint()?, r.varint()?, r.varint()?)))(),
            21 => r.varint().map(|n| Attr::Fields(vec![("distinct", Field::Attr(n))])),
            22 => r.varint().and_then(|f| Some(Attr::File(f, r.numbers()?))),
            _ => return Err(No::Opaque),
        };
        a.ok_or(No::Damaged)
    }

    fn vhlo_attr(&self, r: &mut R) -> Result<Attr<'static>, No> {
        let code = r.varint().ok_or(No::Damaged)?;
        if let Some((_, names)) = ENUMS.iter().find(|(c, _)| *c == code) {
            let n = r.varint().ok_or(No::Damaged)?;
            return names.get(n as usize).filter(|s| !s.is_empty()).map(|s| Attr::Name(s)).ok_or(No::Damaged);
        }
        let mut fields = |form: &[(&'static str, u8)]| -> Option<Attr<'static>> {
            let mut out = Vec::new();
            for (name, kind) in form {
                out.push((*name, match kind {
                    b'i' => Field::Int(r.svarint()?),
                    b'l' => Field::Ints(r.signed()?),
                    b'd' => Field::Double(r.svarint()? as u64),
                    b'a' => Field::Attr(r.varint()?),
                    // An attribute that may be missing: a number says so, or a flag in it.
                    k => {
                        let n = r.varint()?;
                        if n == 0 || *k == b'f' && n & 1 == 0 {
                            continue;
                        }
                        Field::Attr(if *k == b'f' { n >> 1 } else { r.varint()? })
                    }
                }));
            }
            Some(Attr::Fields(out))
        };
        let a = match code {
            10 => fields(&[("output_tuple_indices", b'l'), ("operand_index", b'i'), ("operand_tuple_indices", b'l')]),
            18 => fields(&[("bounds", b'l')]),
            20 => fields(&[("atol", b'd'), ("rtol", b'd'), ("ulps", b'i'), ("mode", b'a')]),
            21 => fields(&[("pre_size", b'i'), ("size", b'i')]),
            22 => fields(&[("name", b'a'), ("sub_axis_info", b'o')]),
            23 => fields(&[("mesh", b'a'), ("axes", b'a')]),
            24 => fields(&[("name", b'a'), ("size", b'i')]),
            25 => fields(&[("axes", b'a'), ("device_ids", b'f')]),
            1 => r.numbers().map(Attr::List),
            2 => r.varint().filter(|n| *n < 2).map(|n| Attr::Bool(n == 1)),
            6 => r.count(2).and_then(|n| (0..n).map(|_| Some((r.varint()?, r.varint()?))).collect::<Option<_>>()).map(Attr::Map),
            8 => self.float(r),
            9 => self.int(r),
            14 => r.varint().map(Attr::String),
            15 => Self::data(r, "vhlo", false),
            17 => r.varint().map(Attr::Type),
            _ => return Err(No::Opaque),
        };
        a.ok_or(No::Damaged)
    }

    pub fn ty(&self, i: u64) -> Result<Type<'_>, No> {
        let e = self.entry(&self.types, i).ok_or(No::Damaged)?;
        let head = self.head(e);
        if !e.custom {
            return Ok(Type::Text(head.strip_suffix(b"\0").unwrap_or(head)));
        }
        let mut r = R::new(head);
        let t = match self.dialect(e.dialect) {
            b"builtin" => Self::builtin_type(&mut r)?,
            b"vhlo" => Self::vhlo_type(&mut r)?,
            _ => return Err(No::Opaque),
        };
        if r.at as u64 == e.size { Ok(t) } else { Err(No::Damaged) }
    }

    fn shaped(r: &mut R, name: &'static str) -> Option<Type<'static>> {
        Some(Type::Shaped(name, r.signed()?, r.varint()?))
    }

    fn builtin_type(r: &mut R) -> Result<Type<'static>, No> {
        let code = r.varint().ok_or(No::Damaged)?;
        let named = |s| Some(Type::Scalar(Scalar::Named(s)));
        let t = match code {
            0 => r.varint().map(|n| Type::Scalar(Scalar::Int(n & 3, n >> 2))),
            1 => named("index"),
            2 => r.numbers().and_then(|a| Some(Type::Function(a, r.numbers()?))),
            3 => named("bf16"),
            4 => named("f16"),
            5 => named("f32"),
            6 => named("f64"),
            7 => named("f80"),
            8 => named("f128"),
            9 => r.varint().map(Type::Complex),
            10 => Self::shaped(r, "memref").and_then(|t| r.varint().map(|_| t)),
            11 => r.varint().and_then(|_| Self::shaped(r, "memref")).and_then(|t| r.varint().map(|_| t)),
            12 => named("none"),
            13 => Self::shaped(r, "tensor"),
            14 => r.varint().and_then(|_| Self::shaped(r, "tensor")),
            15 => r.numbers().map(|n| Type::Several("tuple", n)),
            16 => r.varint().map(|n| Type::Unranked("memref", n)),
            17 => r.varint().and_then(|_| r.varint()).map(|n| Type::Unranked("memref", n)),
            18 => r.varint().map(|n| Type::Unranked("tensor", n)),
            19 => Self::shaped(r, "vector"),
            20 => r.count(1).and_then(|n| r.take(n)).and_then(|_| Self::shaped(r, "vector")),
            21..=33 => named(FLOATS[code as usize - 21]),
            _ => return Err(No::Opaque),
        };
        t.ok_or(No::Damaged)
    }

    fn vhlo_type(r: &mut R) -> Result<Type<'static>, No> {
        let code = r.varint().ok_or(No::Damaged)?;
        if let Some(s) = vhlo_scalar(code) {
            return Ok(Type::Scalar(s));
        }
        let t = match code {
            1 => r.varint().map(Type::Complex),
            8 => r.numbers().and_then(|a| Some(Type::Function(a, r.numbers()?))),
            20 => Self::shaped(r, "tensor"),
            21 => r.varint().and_then(|_| Self::shaped(r, "tensor")),
            23 => r.numbers().map(|n| Type::Several("tuple", n)),
            24 => (|| {
                let (_, stored, real, scale, zero) = (r.varint()?, r.varint()?, r.varint()?, r.svarint()? as u64, r.svarint()?);
                (r.svarint()?, r.svarint()?);
                Some(Type::Quantized { stored, real, scales: vec![scale], zeros: vec![zero], axis: None })
            })(),
            25 => r.varint().map(|n| Type::Unranked("tensor", n)),
            30 => (|| {
                let (_, stored, real, axis) = (r.varint()?, r.varint()?, r.varint()?, r.varint()?);
                (r.svarint()?, r.svarint()?);
                let scales = r.signed()?.into_iter().map(|n| n as u64).collect();
                Some(Type::Quantized { stored, real, scales, zeros: r.signed()?, axis: Some(axis) })
            })(),
            41 => Self::shaped(r, "buffer"),
            42 => r.numbers().map(|n| Type::Several("future", n)),
            _ => return Err(No::Opaque),
        };
        t.ok_or(No::Damaged)
    }

    /// The element of a tensor: how it is stored, whether it is two of these, and the type that says so.
    pub fn element(&self, of: u64) -> Option<(Scalar, bool)> {
        match self.ty(of).ok()? {
            Type::Scalar(s) => Some((s, false)),
            Type::Complex(n) => if let Type::Scalar(s) = self.ty(n).ok()? { Some((s, true)) } else { None },
            Type::Quantized { stored, .. } => if let Type::Scalar(s) = self.ty(stored).ok()? { Some((s, false)) } else { None },
            _ => None,
        }
    }
}

pub fn number(out: &mut Vec<u8>, n: i64) {
    if n < 0 {
        out.push(b'-');
    }
    let (mut n, at) = (n.unsigned_abs(), out.len());
    loop {
        out.insert(at, b'0' + (n % 10) as u8);
        n /= 10;
        if n == 0 {
            return;
        }
    }
}

/// `f16` or `bf16` as the bits of an `f32`.
fn widen(bits: u32, brain: bool) -> u32 {
    if brain {
        return bits << 16;
    }
    let (sign, exp, frac) = ((bits & 0x8000) << 16, bits >> 10 & 0x1F, bits & 0x3FF);
    match exp {
        0 if frac == 0 => sign,
        0 => {
            let up = frac.leading_zeros() - 21;
            sign | (113 - up) << 23 | (frac << (13 + up)) & 0x7F_FFFF
        }
        0x1F => sign | 0xFF << 23 | frac << 13,
        _ => sign | (exp + 112) << 23 | frac << 13,
    }
}

/// Shows entries. The visits are counted over the whole file.
pub struct Show<'t> {
    pub t: &'t Tables,
    pub visits: u64,
    left: u32,
}

impl<'t> Show<'t> {
    pub fn new(t: &'t Tables, visits: u64) -> Show<'t> {
        Show { t, visits, left: 0 }
    }

    fn visit(&mut self, depth: u32) -> bool {
        if depth > MOST_DEPTH || self.left == 0 || self.visits >= ALL_VISITS {
            return false;
        }
        self.left -= 1;
        self.visits += 1;
        true
    }

    /// For the next entry: how much can be visited for it.
    pub fn start(&mut self) {
        self.left = MOST_VISITS;
    }

    pub fn type_text(&mut self, of: u64) -> Vec<u8> {
        self.start();
        let mut out = Vec::new();
        self.type_into(of, &mut out, 0);
        out
    }

    fn type_into(&mut self, of: u64, out: &mut Vec<u8>, depth: u32) {
        let t = self.t;
        let ty = if self.visit(depth) { t.ty(of).ok() } else { None };
        let list = |me: &mut Self, out: &mut Vec<u8>, open: &str, items: &[u64], close: &str| {
            out.extend_from_slice(open.as_bytes());
            for (i, n) in items.iter().enumerate() {
                if i > 0 {
                    out.extend_from_slice(b", ");
                }
                if me.left == 0 {
                    out.extend_from_slice(b"...");
                    break;
                }
                me.type_into(*n, out, depth + 1);
            }
            out.extend_from_slice(close.as_bytes());
        };
        match ty {
            None => {
                out.extend_from_slice(b"<type ");
                number(out, of as i64);
                out.push(b'>');
            }
            Some(Type::Text(s)) => out.extend_from_slice(&s[..s.len().min(4096)]),
            Some(Type::Scalar(s)) => s.text(out),
            Some(Type::Complex(n)) => list(self, out, "complex<", &[n], ">"),
            Some(Type::Function(a, b)) => {
                list(self, out, "(", &a, ")");
                list(self, out, " -> (", &b, ")");
            }
            Some(Type::Several(name, items)) => {
                out.extend_from_slice(name.as_bytes());
                list(self, out, "<", &items, ">");
            }
            Some(Type::Shaped(name, shape, element)) => {
                out.extend_from_slice(name.as_bytes());
                out.push(b'<');
                for n in shape {
                    if n < 0 { out.push(b'?') } else { number(out, n) }
                    out.push(b'x');
                }
                list(self, out, "", &[element], ">");
            }
            Some(Type::Unranked(name, element)) => {
                out.extend_from_slice(name.as_bytes());
                list(self, out, "<*x", &[element], ">");
            }
            Some(Type::Quantized { stored, real, .. }) => list(self, out, "!quant.uniform<", &[stored, real], ">"),
        }
    }

    pub fn value(&mut self, pool: &mut Pool, of: u64) -> PV {
        self.start();
        self.attr(pool, of, 0)
    }

    fn string(&self, pool: &mut Pool, i: u64) -> PV {
        self.t.string(i).map_or(PV::Null, |s| pool.text(s))
    }

    /// What there is to say about an attribute that is not shown: its number.
    fn other(of: u64) -> PV {
        PV::map(vec![("attribute", PV::int(of))])
    }

    fn typed(&mut self, pool: &mut Pool, of: u64, depth: u32) -> PV {
        let mut out = Vec::new();
        self.type_into(of, &mut out, depth);
        pool.text(&out)
    }

    fn attr(&mut self, pool: &mut Pool, of: u64, depth: u32) -> PV {
        let t = self.t;
        let Some(Ok(a)) = self.visit(depth).then(|| t.attr(of)) else { return Self::other(of) };
        match a {
            Attr::Text(s) => match parameter(pool, s, of).and_then(|p| p.value.into_iter().find(|(k, _)| *k == "type")) {
                Some(ty) => PV::map(vec![("tensor", PV::int(of)), ty]),
                None => pool.text(s),
            },
            Attr::List(items) => PV::List(items.into_iter().map(|n| self.attr(pool, n, depth + 1)).collect()),
            Attr::Map(items) => {
                let mut out: Vec<(PV, PV)> = Vec::new();
                let mut names: Vec<&[u8]> = Vec::new();
                for (k, v) in items {
                    // A key that is there again would make the map invalid.
                    let Ok(Attr::String(k)) = t.attr(k) else { continue };
                    let Some(k) = t.string(k).filter(|k| !names.contains(k)) else { continue };
                    names.push(k);
                    let k = pool.text(k);
                    out.push((k, self.attr(pool, v, depth + 1)));
                }
                PV::Map(out)
            }
            Attr::String(s) => self.string(pool, s),
            Attr::Symbol(path) => {
                let mut out = Vec::new();
                for (i, n) in path.into_iter().enumerate() {
                    out.extend_from_slice(if i > 0 { b"::@" } else { b"@" });
                    // An attribute with the name, or for the parts after the first one with a reference to that.
                    let name = match t.attr(n) {
                        Ok(Attr::Symbol(inner)) if i > 0 => inner.first().and_then(|n| t.attr(*n).ok()),
                        found => found.ok(),
                    };
                    let Some(Attr::String(name)) = name else {
                        out.push(b'?');
                        continue;
                    };
                    out.extend_from_slice(t.string(name).unwrap_or(b"?"));
                }
                pool.text(&out)
            }
            Attr::Type(n) => self.typed(pool, n, depth + 1),
            Attr::Unit => PV::Bool(true),
            Attr::Bool(b) => PV::Bool(b),
            Attr::Int(n) => PV::Int(n),
            Attr::Float(ty, bits) => match t.element(ty) {
                Some((Scalar::Named("f64"), _)) => PV::Float64(bits as u64),
                Some((Scalar::Named("f32"), _)) => PV::Float32(bits as u32),
                Some((Scalar::Named(s @ ("f16" | "bf16")), _)) => PV::Float32(widen(bits as u32, s == "bf16")),
                _ => {
                    let ty = self.typed(pool, ty, depth + 1);
                    PV::map(vec![("bits", pool_wide(pool, bits)), ("type", ty)])
                }
            },
            Attr::Name(s) => PV::Str(s),
            Attr::File(..) | Attr::Named(..) | Attr::Fused(_) | Attr::Nowhere => self.location(pool, of).unwrap_or(PV::Null),
            Attr::Data { source, of: ty, .. } => {
                let shown = self.numbers(of);
                match shown {
                    Some(n) if source == "array" => PV::List(n),
                    n => {
                        let mut out = vec![("tensor", PV::int(of)), ("type", self.typed(pool, ty, depth + 1))];
                        if let Some(n) = n {
                            out.push(("values", PV::List(n)));
                        }
                        PV::map(out)
                    }
                }
            }
            Attr::Resource(ty, _) => PV::map(vec![("tensor", PV::int(of)), ("type", self.typed(pool, ty, depth + 1))]),
            Attr::Strings(ty, _, names) => {
                let shown = names.iter().take(SHOWN as usize).map(|n| self.string(pool, *n)).collect();
                PV::map(vec![("tensor", PV::int(of)), ("type", self.typed(pool, ty, depth + 1)), ("values", PV::List(shown))])
            }
            Attr::Sparse(ty, indices, values) => {
                PV::map(vec![("type", self.typed(pool, ty, depth + 1)), ("indices", self.attr(pool, indices, depth + 1)), ("sparse_values", self.attr(pool, values, depth + 1))])
            }
            Attr::Fields(fields) => {
                let show = |me: &mut Self, pool: &mut Pool, f: Field| match f {
                    Field::Int(n) => PV::Int(n.into()),
                    Field::Ints(n) => PV::List(n.into_iter().map(|n| PV::Int(n.into())).collect()),
                    Field::Double(n) => PV::Float64(n),
                    Field::Attr(n) => me.attr(pool, n, depth + 1),
                };
                PV::map(fields.into_iter().map(|(k, f)| (k, show(self, pool, f))).collect())
            }
        }
    }

    /// The integers of a short tensor or array.
    fn numbers(&self, of: u64) -> Option<Vec<PV>> {
        let t = self.t;
        let Ok(Attr::Data { of: ty, count, at, length, .. }) = t.attr(of) else { return None };
        let (element, count) = match count {
            Some(n) => (ty, n),
            None => {
                let Ok(Type::Shaped(_, shape, element)) = t.ty(ty) else { return None };
                (element, elements(&shape)?)
            }
        };
        let Some((Scalar::Int(sign, width), false)) = t.element(element) else {
            return (count == 0).then(Vec::new);
        };
        if count > SHOWN || !(1..=64).contains(&width) {
            return None;
        }
        let data = t.head(t.entry(&t.attrs, of)?).get(at as usize..(at + length) as usize)?;
        let size = width.div_ceil(8) as usize;
        let splat = count > 1 && data.len() == if width == 1 { 1 } else { size } && (width > 1 || count > 8 || matches!(data, [0 | 0xFF]));
        let one = |i: u64| {
            let i = if splat { 0 } else { i as usize };
            if width == 1 {
                return data.get(i / 8).map(|b| PV::Bool(b >> (i % 8) & 1 == 1));
            }
            let n = data.get(i * size..(i + 1) * size)?.iter().rev().fold(0u64, |n, b| n << 8 | u64::from(*b));
            Some(PV::Int(if sign == 2 { n.into() } else { (((n << (64 - width)) as i64) >> (64 - width)).into() }))
        };
        (0..count).map(one).collect()
    }

    /// `{name, file, line, column}`: the first of each that is found on the way in.
    pub fn location(&mut self, pool: &mut Pool, of: u64) -> Option<PV> {
        let (mut at, mut name, mut place) = (of, None, None);
        for _ in 0..MOST_DEPTH {
            match self.t.attr(at) {
                Ok(Attr::Named(n, child)) => {
                    if let (None, Ok(Attr::String(n))) = (&name, self.t.attr(n)) {
                        name = Some(self.string(pool, n));
                    }
                    at = child;
                }
                Ok(Attr::Fused(items)) if !items.is_empty() => at = items[0],
                Ok(Attr::File(file, numbers)) => {
                    if let Ok(Attr::String(file)) = self.t.attr(file) {
                        place = Some((self.string(pool, file), numbers));
                    }
                    break;
                }
                _ => break,
            }
        }
        let mut out: Vec<(&'static str, PV)> = name.map(|n| ("name", n)).into_iter().collect();
        if let Some((file, numbers)) = place {
            out.push(("file", file));
            out.extend(["line", "column"].into_iter().zip(numbers).map(|(k, n)| (k, PV::int(n))));
        }
        (!out.is_empty()).then(|| PV::map(out))
    }
}

fn pool_wide(pool: &mut Pool, bits: u128) -> PV {
    if bits <= i128::MAX as u128 { PV::Int(bits as i128) } else { pool.bytes(&bits.to_le_bytes()) }
}

fn elements(shape: &[i64]) -> Option<u64> {
    shape.iter().try_fold(1u64, |n, d| n.checked_mul(u64::try_from(*d).ok()?))
}

/// A tensor whose data an attribute has or leads to.
pub struct Found {
    pub value: Vec<(&'static str, PV)>,
    pub place: Option<(u64, u64)>,
    pub error: Option<&'static str>,
}

impl Show<'_> {
    /// The tensor of attribute `of`, if it is one.
    pub fn tensor(&mut self, pool: &mut Pool, of: u64) -> Option<Found> {
        let t = self.t;
        let e = t.entry(&t.attrs, of)?;
        let mut own = b"attr".to_vec();
        number(&mut own, of as i64);
        let (source, ty, count, mut place) = match t.attr(of).ok()? {
            Attr::Data { source, of, count, at, length } => (source, of, count, Some((e.offset + at, length))),
            Attr::Resource(ty, handle) => {
                let r = t.resource(handle);
                own = r.and_then(|r| t.string(r.key)).map_or(own, <[u8]>::to_vec);
                ("resource", ty, None, r.and_then(|r| r.data))
            }
            Attr::Strings(ty, splat, names) => {
                let shape = if let Ok(Type::Shaped(_, shape, _)) = t.ty(ty) { dims(&shape) } else { PV::Null };
                let ty = self.type_text(ty);
                let mut value = vec![("name", pool.text(&own)), ("source", PV::Str("strings")), ("attribute", PV::int(of)), ("type", pool.text(&ty)), ("dtype", PV::Str("STRING")), ("shape", shape), ("strings", PV::int(names.len() as u64))];
                if splat {
                    value.push(("splat", PV::Bool(true)));
                }
                return Some(Found { value, place: None, error: None });
            }
            Attr::Text(s) => return parameter(pool, s, of),
            _ => return None,
        };
        let mut value = vec![("name", pool.text(&own)), ("source", PV::Str(source)), ("attribute", PV::int(of))];
        let (shape, element) = match (count, t.ty(ty)) {
            (Some(n), _) => (Some(vec![i64::try_from(n).unwrap_or(-1)]), Some(ty)),
            (None, Ok(Type::Shaped(_, shape, element))) => (Some(shape), Some(element)),
            _ => (None, None),
        };
        let text = self.type_text(ty);
        value.push(("type", pool.text(&text)));
        let scalar = element.and_then(|n| t.element(n));
        if let Some((s, two)) = scalar {
            let dtype = match (s, two) {
                (_, false) => s.dtype(),
                (Scalar::Named("f32"), true) => Some("C64"),
                (Scalar::Named("f64"), true) => Some("C128"),
                _ => None,
            };
            value.extend(dtype.map(|d| ("dtype", PV::Str(d))));
        }
        if let Some(element) = element {
            let text = self.type_text(element);
            value.push(("element", pool.text(&text)));
            if let Ok(Type::Quantized { scales, zeros, axis, .. }) = t.ty(element) {
                let zeros = zeros.into_iter().map(|n| PV::Int(n.into())).collect();
                let mut q = vec![("scale", PV::List(scales.into_iter().map(PV::Float64).collect())), ("zero_point", PV::List(zeros))];
                q.extend(axis.map(|a| ("axis", PV::int(a))));
                value.push(("quantization", PV::map(q)));
            }
        }
        value.push(("shape", shape.as_deref().map_or(PV::Null, dims)));
        let mut error = None;
        match place {
            None => error = Some("the data of the tensor is not there"),
            Some((_, length)) => {
                value.push(("nbytes", PV::int(length)));
                let count = shape.as_deref().and_then(elements);
                if let (Some(count), Some((s, two))) = (count, scalar) {
                    let bits = matches!(s, Scalar::Int(_, 1)) && !two;
                    let one = if bits { Some(1) } else { s.bytes().map(|n| if two { 2 * n } else { n }) };
                    let whole = if bits { Some(count.div_ceil(8)) } else { one.and_then(|n| n.checked_mul(count)) };
                    let byte = || t.head(e).last().is_some_and(|b| matches!(b, 0 | 0xFF));
                    if one == Some(length) && count > 1 && (whole != Some(length) || bits && byte()) {
                        value.push(("splat", PV::Bool(true)));
                    } else if bits && count > 1 {
                        value.push(("bits", PV::Bool(true)));
                    }
                    if one.is_some() && whole != Some(length) && !(one == Some(length) && count > 1) {
                        error = Some("the data of the tensor does not have the length that its type says");
                        place = place.filter(|_| length > 0);
                    }
                } else if count.is_none() {
                    error = Some("the tensor has data but no fixed shape");
                }
            }
        }
        Some(Found { value, place, error })
    }
}

fn dims(shape: &[i64]) -> PV {
    PV::List(shape.iter().map(|n| if *n < 0 { PV::Null } else { PV::Int((*n).into()) }).collect())
}

/// `#stream.parameter.named<"scope"::"key"> : tensor<2x3xf32>` of IREE: a tensor in another file. It can be without a scope.
fn parameter(pool: &mut Pool, s: &[u8], of: u64) -> Option<Found> {
    let rest = s.strip_prefix(b"#stream.parameter.named<")?;
    let quoted = |s: &[u8]| -> Option<(Vec<u8>, usize)> {
        let (mut out, mut i) = (Vec::new(), 1);
        (*s.first()? == b'"').then_some(())?;
        loop {
            match *s.get(i)? {
                b'"' => return Some((out, i + 1)),
                b'\\' => {
                    out.push(*s.get(i + 1)?);
                    i += 2;
                }
                b => {
                    out.push(b);
                    i += 1;
                }
            }
        }
    };
    let (first, n) = quoted(rest)?;
    let rest = &rest[n..];
    let (scope, key, rest) = match rest.strip_prefix(b"::") {
        Some(rest) => {
            let (key, n) = quoted(rest)?;
            (Some(first), key, &rest[n..])
        }
        None => (None, first, rest),
    };
    let from = rest.windows(7).position(|w| w == b"tensor<")? + 7;
    let ty = &rest[from..];
    let ty = &ty[..ty.iter().position(|b| *b == b'>')?];
    let mut parts: Vec<&[u8]> = ty.split(|b| *b == b'x').collect();
    let element = parts.pop()?;
    let mut shape = Vec::new();
    for p in parts {
        shape.push(match p {
            b"?" => -1,
            p => core::str::from_utf8(p).ok()?.trim().parse().ok()?,
        });
    }
    let named = ["f16", "bf16", "f32", "f64", "index", "f8E4M3FN", "f8E5M2"].into_iter().find(|n| n.as_bytes() == element).map(Scalar::Named);
    let int = |b: &[u8], sign| core::str::from_utf8(b).ok()?.parse().ok().map(|n| Scalar::Int(sign, n));
    let scalar = named.or_else(|| match element {
        [b'i', n @ ..] => int(n, 0),
        [b's', b'i', n @ ..] => int(n, 1),
        [b'u', b'i', n @ ..] => int(n, 2),
        _ => None,
    });
    let text = [b"tensor<", ty, b">"].concat();
    let mut value = vec![("name", pool.text(&key)), ("source", PV::Str("external")), ("attribute", PV::int(of)), ("type", pool.text(&text)), ("element", pool.text(element)), ("shape", dims(&shape))];
    value.extend(scope.map(|s| ("scope", pool.text(&s))));
    value.extend(scalar.and_then(Scalar::dtype).map(|d| ("dtype", PV::Str(d))));
    Some(Found { value, place: None, error: None })
}

pub fn span(source: u64, place: (u64, u64)) -> Span {
    Span { source, offset: place.0, length: place.1 }
}
