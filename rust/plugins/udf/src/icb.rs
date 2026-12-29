//! File entries, which are the inodes of UDF, and where the bytes of a file are.

use alloc::vec::Vec;
use pparse_sdk::disk::{Fields, Say};
use pparse_sdk::fs::*;
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::File;

use crate::tag::*;
use crate::volume::Volume;

/// Kinds of files.
pub const DIRECTORY: u8 = 4;
pub const SYMLINK: u8 = 12;
pub const STREAMS: u8 = 13;
pub const VIRTUAL: u8 = 248;
/// How often an entry can be replaced by a newer one, blocks with extents of one file, and how many runs they can have.
const NEWER: usize = 64;
const BLOCKS: usize = 512;
const RUNS: usize = 1 << 18;

const NO_ENTRY: &str = "there is no file entry where the name says it is";
const CHECKSUM: &str = "the checksum of the file entry is wrong";
const CUT_ENTRY: &str = "the disk ends before the file entry";
const NO_EXTENTS: &str = "the list of extents goes on where there is none";
const SHORT: &str = "the extents end before the file does";
const OUTSIDE: &str = "an extent lies outside of its partition";
const MANY: &str = "the file has more extents than what is read";
pub const MESSAGES: [&str; 7] = [NO_ENTRY, CHECKSUM, CUT_ENTRY, NO_EXTENTS, SHORT, OUTSIDE, MANY];

#[derive(Clone, Default, Debug)]
pub struct Icb {
    pub kind: u8,
    flags: u64,
    strategy: u64,
    uid: u64,
    gid: u64,
    permissions: u64,
    pub links: u64,
    pub size: u64,
    /// Read, written, changed, created.
    times: [Option<[u8; 12]>; 4],
    /// Major and minor number.
    device: Option<(u64, u64)>,
    /// The directory of its streams.
    pub streams: Option<At>,
    /// The extents, or the bytes of the file, and where they are on the disk.
    list: Vec<u8>,
    at: u64,
    right: bool,
}

impl Icb {
    /// From a block, which is at `at` on the disk.
    pub fn parse(b: &[u8], at: u64) -> Option<Icb> {
        let new = match tag(b)? {
            FILE => false,
            EXTENDED => true,
            _ => return None,
        };
        let (own, extra) = if new { (208, n32(b, 208)) } else { (168, n32(b, 168)) };
        let list = own + 8 + usize::try_from(extra).ok()?;
        let attributes = b.get(own + 8..list)?;
        let part = b.get(list..list.checked_add(n32(b, own + 4) as usize)?)?;
        let time = |at: usize| b[at..at + 12].try_into().ok();
        let times = if new { [time(80), time(92), time(116), time(104)] } else { [time(72), time(84), time(96), None] };
        let mut device = None;
        let mut rest = attributes.get(24..).unwrap_or(&[]);
        while rest.len() >= 24 {
            if n32(rest, 0) == 12 && rest[4] == 1 {
                device = Some((n32(rest, 16), n32(rest, 20)));
            }
            rest = rest.get((n32(rest, 8) as usize).max(12)..).unwrap_or(&[]);
        }
        Some(Icb {
            kind: b[27],
            flags: n16(b, 34),
            strategy: n16(b, 20),
            uid: n32(b, 36),
            gid: n32(b, 40),
            permissions: n32(b, 44),
            links: n16(b, 48),
            size: n64(b, 56),
            times,
            device,
            streams: Some(long(b, 152)).filter(|(n, _)| new && *n > 0).map(|(_, at)| at),
            list: part.to_vec(),
            at: at + list as u64,
            right: right(b),
        })
    }

    pub fn fault(&self) -> Option<Fault> {
        (!self.right).then_some((ErrorCode::Malformed, CHECKSUM))
    }

    pub fn typeflag(&self) -> &'static str {
        match self.kind {
            DIRECTORY | STREAMS => "directory",
            // Those in which video lies are found by other means as well.
            0 | 5 | 249 => "regular",
            6 => "blockdev",
            7 => "chardev",
            9 => "fifo",
            10 => "socket",
            SYMLINK => "symlink",
            _ => "other",
        }
    }

    pub fn fields(&self, to: &mut Fields) {
        let p = self.permissions;
        let special = [(64, 0o4000), (128, 0o2000), (256, 0o1000)].iter().filter(|(bit, _)| self.flags & bit != 0).map(|(_, m)| m).sum::<u64>();
        to.push(("mode", Say::Int(p & 7 | p >> 2 & 0o70 | p >> 4 & 0o700 | special)));
        // Nobody is -1.
        to.extend([("uid", self.uid), ("gid", self.gid)].into_iter().filter(|(_, n)| *n != 0xffff_ffff).map(|(k, n)| (k, Say::Int(n))));
        for (t, (key, ns)) in self.times.iter().zip([("atime", "atime_ns"), ("mtime", "mtime_ns"), ("ctime", "ctime_ns"), ("crtime", "crtime_ns")]) {
            if let Some(t) = t {
                time(to, key, ns, t);
            }
        }
        if matches!(self.kind, 6 | 7) {
            to.extend(self.device.map(|(a, b)| ("rdev", Say::Ints(alloc::vec![a, b]))));
        }
    }
}

/// The entry at a place. On discs that are written once, a newer one can stand behind it.
pub fn read(f: &File, v: &Volume, mut at: At) -> Result<Result<Icb, Fault>, Miss> {
    let mut found = Err((ErrorCode::Malformed, NO_ENTRY));
    for _ in 0..NEWER {
        let Some((n, _)) = v.place(at) else { break };
        let b = match f.around(n * v.block, v.block) {
            Err(Miss::Cut) if found.is_err() => return Ok(Err((ErrorCode::Truncated, CUT_ENTRY))),
            Err(Miss::Cut) => break,
            b => b?,
        };
        let Some(i) = Icb::parse(b, n * v.block).filter(|_| n32(b, 12) == at.block) else { break };
        let chain = i.strategy == 4096;
        found = Ok(i);
        let next = v.place(At { block: at.block + 1, ..at }).filter(|_| chain);
        let Some((n, _)) = next else { break };
        let b = match f.around(n * v.block, 64) {
            Err(Miss::Cut) => break,
            b => b?,
        };
        if tag(b) != Some(INDIRECT) || long(b, 36).0 == 0 {
            break;
        }
        at = long(b, 36).1;
    }
    Ok(found)
}

/// Where the bytes of a file are. `part` is the partition of its entry.
pub fn extents(f: &File, v: &Volume, part: u64, i: &Icb) -> Result<(Vec<Piece>, Option<Fault>), Miss> {
    let mut out = Vec::new();
    let mut left = i.size;
    let bad = |m| Some((ErrorCode::Malformed, m));
    let step = match i.flags & 7 {
        0 => 8,
        1 => 16,
        2 => 20,
        3 => {
            let have = (i.list.len() as u64).min(left);
            add_piece(&mut out, Piece::Disk(i.at, have));
            return Ok((out, if have < left { bad(SHORT) } else { None }));
        }
        _ => return Ok((out, bad(NO_EXTENTS))),
    };
    let mut list = i.list.clone();
    let (mut blocks, mut runs) = (0, 0);
    let mut pos = 0;
    while left > 0 {
        let Some(e) = list.get(pos..pos + step) else { return Ok((out, bad(SHORT))) };
        pos += step;
        let (mut n, kind) = (n32(e, 0) & 0x3fff_ffff, n32(e, 0) >> 30);
        let mut at = match step {
            8 => At { block: n32(e, 4), part },
            16 => long(e, 0).1,
            _ => At { block: n32(e, 12), part: n16(e, 16) },
        };
        if n == 0 {
            return Ok((out, bad(SHORT)));
        }
        if kind == 3 {
            blocks += 1;
            if blocks > BLOCKS {
                return Ok((out, Some((ErrorCode::Limit, MANY))));
            }
            let Some((n, _)) = v.place(at) else { return Ok((out, bad(NO_EXTENTS))) };
            let b = match f.around(n * v.block, v.block) {
                Err(Miss::Cut) => return Ok((out, Some((ErrorCode::Truncated, CUT_ENTRY)))),
                b => b?,
            };
            let Some(l) = b.get(24..24 + n32(b, 20) as usize).filter(|_| tag(b) == Some(EXTENTS)) else { return Ok((out, bad(NO_EXTENTS))) };
            (list, pos) = (l.to_vec(), 0);
            continue;
        }
        n = n.min(left);
        left -= n;
        if kind != 0 {
            add_piece(&mut out, Piece::Zeros(n));
            continue;
        }
        while n > 0 {
            runs += 1;
            if runs > RUNS || out.len() > MOST_PIECES {
                return Ok((out, Some((ErrorCode::Limit, MANY))));
            }
            let Some((place, run)) = v.place(at) else { return Ok((out, bad(OUTSIDE))) };
            let take = n.min(run.saturating_mul(v.block));
            add_piece(&mut out, Piece::Disk(place * v.block, take));
            n -= take;
            at.block += run;
        }
    }
    Ok((out, None))
}

/// The first `n` bytes.
pub fn bytes(f: &File, pieces: &[Piece], n: u64) -> Result<Vec<u8>, Miss> {
    let mut out = Vec::new();
    let mut need = false;
    for p in pieces {
        let left = n - out.len() as u64;
        match p {
            Piece::Disk(at, n) => match f.get(*at, left.min(*n)) {
                // The rest is asked for at once.
                Err(Miss::Need) => {
                    need = true;
                    out.resize(out.len() + left.min(*n) as usize, 0);
                }
                b => out.extend_from_slice(b?),
            },
            p => out.resize(out.len() + left.min(p.length()) as usize, 0),
        }
    }
    if need { Err(Miss::Need) } else { Ok(out) }
}
