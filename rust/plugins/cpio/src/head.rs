//! The headers of the five variants, as tables. The new ones have their numbers in hexadecimal, `odc` in octal, and the oldest in binary, in the byte order of the
//! computer that wrote them: 16 bits each, and numbers of 32 bits with the upper half first in either order.

/// A field: its name, where it is and how long.
type Field = (&'static str, usize, usize);

const NEWC: [Field; 13] = [
    ("inode", 6, 8), ("mode", 14, 8), ("uid", 22, 8), ("gid", 30, 8), ("nlink", 38, 8), ("mtime", 46, 8), ("size", 54, 8),
    ("devmajor", 62, 8), ("devminor", 70, 8), ("rdevmajor", 78, 8), ("rdevminor", 86, 8), ("name length", 94, 8), ("checksum", 102, 8),
];
const ODC: [Field; 10] = [
    ("dev", 6, 6), ("inode", 12, 6), ("mode", 18, 6), ("uid", 24, 6), ("gid", 30, 6), ("nlink", 36, 6), ("rdev", 42, 6), ("mtime", 48, 11), ("name length", 59, 6), ("size", 65, 11),
];
const OLD: [Field; 10] = [
    ("dev", 2, 2), ("inode", 4, 2), ("mode", 6, 2), ("uid", 8, 2), ("gid", 10, 2), ("nlink", 12, 2), ("rdev", 14, 2), ("mtime", 16, 4), ("name length", 20, 2), ("size", 22, 4),
];

/// The longest header.
pub const LONGEST: u64 = 110;
pub const LAST: &[u8] = b"TRAILER!!!";
const MAX_NAME: u64 = 64 << 10;

pub const REGULAR: u64 = 0o100000;
pub const SYMLINK: u64 = 0o120000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Newc,
    Crc,
    Odc,
    Little,
    Big,
}

impl Kind {
    pub const ALL: [Kind; 5] = [Kind::Newc, Kind::Crc, Kind::Odc, Kind::Little, Kind::Big];

    pub const fn mark(self) -> &'static [u8] {
        match self {
            Kind::Newc => b"070701",
            Kind::Crc => b"070702",
            Kind::Odc => b"070707",
            Kind::Little => b"\xc7\x71",
            Kind::Big => b"\x71\xc7",
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Kind::Newc => "newc",
            Kind::Crc => "crc",
            Kind::Odc => "odc",
            Kind::Little => "old-little",
            Kind::Big => "old-big",
        }
    }

    pub fn of(b: &[u8]) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| b.starts_with(k.mark()))
    }

    pub const fn length(self) -> u64 {
        match self {
            Kind::Newc | Kind::Crc => 110,
            Kind::Odc => 76,
            Kind::Little | Kind::Big => 26,
        }
    }

    /// Names and data are filled up to a multiple of this.
    const fn align(self) -> u64 {
        match self {
            Kind::Newc | Kind::Crc => 4,
            Kind::Odc => 1,
            Kind::Little | Kind::Big => 2,
        }
    }

    pub const fn fields(self) -> &'static [Field] {
        match self {
            Kind::Newc | Kind::Crc => &NEWC,
            Kind::Odc => &ODC,
            Kind::Little | Kind::Big => &OLD,
        }
    }

    pub fn number(self, b: &[u8]) -> Option<u64> {
        let digits = |radix: u32| b.iter().try_fold(0u64, |n, c| Some(n * u64::from(radix) + u64::from((*c as char).to_digit(radix)?)));
        let half = |b: &[u8]| Some(u64::from(if self == Kind::Little { u16::from_le_bytes(b.try_into().ok()?) } else { u16::from_be_bytes(b.try_into().ok()?) }));
        match self {
            Kind::Newc | Kind::Crc => digits(16),
            Kind::Odc => digits(8),
            Kind::Little | Kind::Big => b.chunks(2).try_fold(0, |n, h| Some(n << 16 | half(h)?)),
        }
    }
}

pub struct Head {
    pub kind: Kind,
    pub inode: u64,
    pub mode: u64,
    pub uid: u64,
    pub gid: u64,
    pub nlink: u64,
    pub mtime: u64,
    pub size: u64,
    pub dev: (u64, u64),
    pub rdev: (u64, u64),
    /// With the zero at its end.
    pub name: u64,
    pub checksum: u64,
}

impl Head {
    /// `None` if a number is none, or if the name has no length that a name can have.
    pub fn parse(b: &[u8]) -> Option<Head> {
        let kind = Kind::of(b)?;
        let get = |name: &str| {
            let (_, at, n) = kind.fields().iter().find(|f| f.0 == name)?;
            kind.number(b.get(*at..at + n)?)
        };
        // Every field has to be a number, also those that say nothing to us.
        if kind.fields().iter().any(|f| get(f.0).is_none()) {
            return None;
        }
        let device = |major: &str, minor: &str, one: &str| match get(one) {
            Some(n) => (n >> 8, n & 0xff),
            None => (get(major).unwrap_or(0), get(minor).unwrap_or(0)),
        };
        let h = Head {
            kind,
            inode: get("inode")?,
            mode: get("mode")?,
            uid: get("uid")?,
            gid: get("gid")?,
            nlink: get("nlink")?,
            mtime: get("mtime")?,
            size: get("size")?,
            dev: device("devmajor", "devminor", "dev"),
            rdev: device("rdevmajor", "rdevminor", "rdev"),
            name: get("name length")?,
            checksum: get("checksum").unwrap_or(0),
        };
        (2..=MAX_NAME).contains(&h.name).then_some(h)
    }

    /// From the start of the header to the data.
    pub fn data(&self) -> u64 {
        (self.kind.length() + self.name).next_multiple_of(self.kind.align())
    }

    /// From the start of the header to the next one.
    pub fn next(&self) -> u64 {
        (self.data() + self.size).next_multiple_of(self.kind.align())
    }

    pub fn file_type(&self) -> u64 {
        self.mode & 0o170000
    }

    /// As tar's are called.
    pub fn typeflag(&self) -> Option<&'static str> {
        Some(match self.file_type() {
            // The oldest programs left the bits out for a file.
            REGULAR | 0 => "regular",
            0o040000 => "directory",
            SYMLINK => "symlink",
            0o020000 => "chardev",
            0o060000 => "blockdev",
            0o010000 => "fifo",
            0o140000 => "socket",
            _ => return None,
        })
    }
}

pub fn until_zero(b: &[u8]) -> &[u8] {
    b.split(|c| *c == 0).next().unwrap_or(b)
}
