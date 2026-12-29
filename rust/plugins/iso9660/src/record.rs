//! A record of a directory, and what Rock Ridge adds to it: the entries of SUSP (IEEE P1281) and RRIP (IEEE P1282).

use alloc::vec::Vec;
use pparse_sdk::disk::{Fields, Say};
use pparse_sdk::fs::{unix_time, utf16};
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::File;

use crate::desc::{both, n16};

/// Bits of the flags.
pub const HIDDEN: u8 = 1;
pub const DIR: u8 = 2;
pub const ASSOCIATED: u8 = 4;
pub const MORE: u8 = 0x80;

/// Places where the entries of one record go on.
const PLACES: usize = 32;
const LONGEST: u64 = 64 << 10;

#[derive(Clone, Copy)]
pub struct Record<'a>(pub &'a [u8]);

impl<'a> Record<'a> {
    /// The record at the start of `b`, which goes to the end of the sector.
    pub fn at(b: &'a [u8]) -> Option<Record<'a>> {
        let n = usize::from(b[0]);
        let r = b.get(..n).filter(|r| n >= 34 && r[32] > 0 && 33 + usize::from(r[32]) <= n)?;
        Some(Record(r))
    }
    /// The first block of its bytes: a record for old attributes can lie before them.
    pub fn first(&self) -> u64 {
        both(self.0, 2).0 + u64::from(self.0[1])
    }
    pub fn size(&self) -> u64 {
        both(self.0, 10).0
    }
    pub fn right(&self) -> bool {
        both(self.0, 2).1 && both(self.0, 10).1
    }
    pub fn flags(&self) -> u8 {
        self.0[25]
    }
    /// Blocks in a row, and blocks between them, if the file is interleaved with others.
    pub fn gaps(&self) -> Option<(u64, u64)> {
        let (unit, gap) = (self.0[26], self.0[27]);
        (unit > 0 && gap > 0).then_some((unit.into(), gap.into()))
    }
    pub fn raw_name(&self) -> &'a [u8] {
        &self.0[33..33 + usize::from(self.0[32])]
    }
    /// Itself, or the directory above.
    pub fn is_dot(&self) -> bool {
        matches!(self.raw_name(), [0 | 1])
    }
    /// Without the version `;1`, and without a dot that nothing follows.
    pub fn name(&self, joliet: bool) -> Vec<u8> {
        let raw = self.raw_name();
        let mut name = if joliet { utf16(&raw.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>()) } else { raw.to_vec() };
        if self.flags() & DIR == 0 && name.ends_with(b";1") {
            name.truncate(name.len() - 2);
            if !joliet && name.ends_with(b".") && name.len() > 1 {
                name.pop();
            }
        }
        name
    }
    pub fn time(&self) -> Option<i64> {
        time(&self.0[18..25])
    }
    /// What is behind the name.
    fn system(&self) -> &'a [u8] {
        let n = usize::from(self.0[32]);
        self.0.get(33 + n + (n + 1) % 2..).unwrap_or(&[])
    }
}

/// Seven bytes: years since 1900, month, day, hour, minute, second, and quarters of an hour east of UTC.
fn time(b: &[u8]) -> Option<i64> {
    let [y, m, d, h, min, s, zone] = b[..] else { return None };
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || h > 23 || min > 59 || s > 60 {
        return None;
    }
    Some(unix_time(1900 + i64::from(y), m.into(), d.into(), h.into(), min.into(), s.into()) - i64::from(zone as i8) * 900)
}

/// Seventeen bytes: digits, hundredths of a second, and the zone. Seconds and nanoseconds.
pub fn long_time(b: &[u8]) -> Option<(i64, u64)> {
    let b = b.get(..17)?;
    let n = |from: usize, to: usize| b[from..to].iter().try_fold(0i64, |v, c| c.is_ascii_digit().then(|| v * 10 + i64::from(c - b'0')));
    let (y, m, d, h, min, s, part) = (n(0, 4)?, n(4, 6)?, n(6, 8)?, n(8, 10)?, n(10, 12)?, n(12, 14)?, n(14, 16)?);
    if y == 0 || !(1..=12).contains(&m) || !(1..=31).contains(&d) || h > 23 || min > 59 || s > 60 {
        return None;
    }
    Some((unix_time(y, m, d, h, min, s) - i64::from(b[16] as i8) * 900, part as u64 * 10_000_000))
}

/// A file that zisofs made smaller.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zisofs {
    /// Two letters: `pz`, or something that isn't known here.
    pub known: bool,
    pub header: u64,
    pub block: u32,
    pub size: u64,
}

/// What the entries behind a name say.
#[derive(Default, Debug)]
pub struct Rock {
    /// There are entries of Rock Ridge.
    pub is: bool,
    pub name: Vec<u8>,
    pub mode: Option<u64>,
    uid: u64,
    gid: u64,
    inode: Option<u64>,
    target: Option<Vec<u8>>,
    /// Written, read, changed, created.
    times: [Option<(i64, u64)>; 4],
    device: Option<(u64, u64)>,
    /// The directory is somewhere else: its block.
    pub child: Option<u64>,
    /// It was moved here, and has its real place elsewhere.
    pub moved: bool,
    pub zisofs: Option<Zisofs>,
    /// Blocks that have more of its entries.
    pub blocks: Vec<u64>,
    pub wrong: bool,
}

const TIMES: [&str; 4] = ["mtime", "atime", "ctime", "crtime"];
const TIMES_NS: [&str; 4] = ["mtime_ns", "atime_ns", "ctime_ns", "crtime_ns"];

/// Where the entries of the root directory begin, if there are any: `SP` is the first of them. A disc that a CD-ROM/XA drive wrote has 14 other bytes there.
pub fn start(root: Record) -> Option<usize> {
    let b = root.system();
    [0, 14].into_iter().find(|at| b.get(*at..at + 6).is_some_and(|b| b == b"SP\x07\x01\xbe\xef"))
}

impl Rock {
    /// `skip`: bytes behind the name that belong to somebody else.
    pub fn read(f: &File, r: Record, skip: usize, block: u64) -> Result<Rock, Miss> {
        let mut rock = Rock::default();
        let mut link = Link::default();
        let mut area = r.system().get(skip..).unwrap_or(&[]);
        for _ in 0..PLACES {
            let mut next = None;
            while area.len() >= 4 && area[0] != 0 {
                let n = usize::from(area[2]);
                let Some(e) = area.get(..n).filter(|_| n >= 4) else {
                    rock.wrong = true;
                    break;
                };
                area = &area[n..];
                match &e[..2] {
                    b"ST" => break,
                    b"CE" if n >= 28 => next = Some((both(e, 4).0, both(e, 12).0, both(e, 20).0)),
                    _ => rock.entry(e, &mut link),
                }
            }
            let Some((at, offset, length)) = next else {
                rock.target = link.target;
                return Ok(rock);
            };
            if length > LONGEST {
                break;
            }
            area = match f.around(at * block + offset, length) {
                Err(Miss::Cut) => break,
                b => b?,
            };
            rock.blocks.extend((at * block + offset) / block..(at * block + offset + length).div_ceil(block));
        }
        (rock.wrong, rock.target) = (true, link.target);
        Ok(rock)
    }

    fn entry(&mut self, e: &[u8], link: &mut Link) {
        let n = e.len();
        let ours = match &e[..2] {
            b"PX" if n >= 36 => {
                (self.mode, self.uid, self.gid) = (Some(both(e, 4).0), both(e, 20).0, both(e, 28).0);
                self.inode = (n >= 44).then(|| both(e, 36).0);
                true
            }
            b"PN" if n >= 20 => {
                let (high, low) = (both(e, 4).0, both(e, 12).0);
                // Some programs write both numbers into one, as old Unix systems had them.
                self.device = Some(if high == 0 && low > 0xff { (low >> 8, low & 0xff) } else { (high, low) });
                true
            }
            b"NM" if n >= 5 => {
                // The bits 2 and 4 stand for the directory itself and the one above.
                if e[4] & 6 == 0 {
                    self.name.extend_from_slice(&e[5..]);
                }
                true
            }
            b"SL" if n >= 5 => {
                link.add(&e[5..]);
                true
            }
            b"TF" if n >= 5 => {
                let size = if e[4] & 0x80 != 0 { 17 } else { 7 };
                let mut at = 5;
                // In the order of the bits: created, written, read, changed.
                for (bit, to) in [(1, 3), (2, 0), (4, 1), (8, 2)] {
                    if e[4] & bit != 0 {
                        self.times[to] = e.get(at..at + size).and_then(|b| if size == 7 { time(b).map(|t| (t, 0)) } else { long_time(b) });
                        at += size;
                    }
                }
                true
            }
            b"CL" if n >= 12 => {
                self.child = Some(both(e, 4).0);
                true
            }
            b"RE" => {
                self.moved = true;
                true
            }
            b"ZF" if n >= 16 => {
                self.zisofs = Some(Zisofs { known: &e[4..6] == b"pz", header: u64::from(e[6]) * 4, block: e[7].into(), size: both(e, 8).0 });
                false
            }
            b"RR" | b"PL" | b"SF" => true,
            b"ER" if n >= 8 => {
                let id = e.get(8..8 + usize::from(e[4])).unwrap_or(&[]);
                [&b"RRIP_1991A"[..], b"IEEE_P1282", b"IEEE_1282"].contains(&id)
            }
            _ => false,
        };
        self.is |= ours;
    }

    pub fn typeflag(&self) -> Option<&'static str> {
        self.mode.map(|m| match m >> 12 & 15 {
            1 => "fifo",
            2 => "chardev",
            4 => "directory",
            6 => "blockdev",
            8 => "regular",
            10 => "symlink",
            12 => "socket",
            _ => "other",
        })
    }

    /// The fields of the value behind the name and the size.
    pub fn fields(&self, v: &mut Fields, recorded: Option<i64>, typeflag: &'static str) {
        if let Some(m) = self.mode {
            v.extend([("mode", Say::Int(m & 0xfff)), ("uid", Say::Int(self.uid)), ("gid", Say::Int(self.gid))]);
        }
        let mut times = self.times;
        times[0] = times[0].or(recorded.map(|t| (t, 0)));
        v.extend(times.iter().zip(TIMES).filter_map(|(t, k)| t.map(|t| (k, Say::Num(t.0.into())))));
        v.extend(times.iter().zip(TIMES_NS).filter_map(|(t, k)| t.filter(|t| t.1 > 0).map(|t| (k, Say::Int(t.1)))));
        v.push(("typeflag", Say::Word(typeflag)));
        v.extend(self.inode.map(|n| ("inode", Say::Int(n))));
        if typeflag == "symlink" {
            v.extend(self.target.clone().map(|t| ("linkname", Say::Text(t))));
        }
        if matches!(typeflag, "chardev" | "blockdev") {
            v.extend(self.device.map(|(a, b)| ("rdev", Say::Ints(alloc::vec![a, b]))));
        }
    }
}

/// The target of a symbolic link, which is stored in parts.
#[derive(Default)]
struct Link {
    target: Option<Vec<u8>>,
    /// The last part goes on in the next one.
    open: bool,
}

impl Link {
    fn add(&mut self, mut b: &[u8]) {
        let to = self.target.get_or_insert_with(Vec::new);
        while let [flags, n, rest @ ..] = b {
            let Some(text) = rest.get(..usize::from(*n)) else { return };
            if !to.is_empty() && !self.open && !to.ends_with(b"/") {
                to.push(b'/');
            }
            match flags & 0xe {
                2 => to.push(b'.'),
                4 => to.extend_from_slice(b".."),
                8 => {
                    to.clear();
                    to.push(b'/');
                }
                _ => to.extend_from_slice(text),
            }
            self.open = flags & 1 != 0;
            b = &rest[text.len()..];
        }
    }
}

/// The blocks of a file of zisofs: (place in the file, length) of each. The file begins with `head`.
pub fn blocks(z: &Zisofs, head: &[u8], stored: u64) -> Option<Vec<(u64, u64)>> {
    let count = z.size.div_ceil(1 << z.block) as usize;
    let all = head.get(z.header as usize..z.header as usize + 4 * (count + 1))?;
    let at = all.chunks_exact(4).map(|b| n16(b, 0) | n16(b, 2) << 16).collect::<Vec<_>>();
    let right = at.is_sorted() && at.first().is_some_and(|a| *a >= z.header + 4 * (count as u64 + 1)) && at.last().is_some_and(|a| *a <= stored);
    right.then(|| at.windows(2).map(|w| (w[0], w[1] - w[0])).collect())
}
