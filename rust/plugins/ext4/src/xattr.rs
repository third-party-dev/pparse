//! Extended attributes: behind the inode, in a block of their own, and large ones in an inode of their own.

use alloc::vec::Vec;
use pparse_sdk::disk::Say;
use pparse_sdk::fs::*;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::File;

use crate::inode::Inode;
use crate::map::{Map, Used};
use crate::sb::{Sb, crc, n16, n32};

pub const MAGIC: u64 = 0xea02_0000;
/// Longer values are only given with their length.
const LONGEST: u64 = 4096;
const PREFIXES: [&str; 9] = ["", "user.", "system.posix_acl_access", "system.posix_acl_default", "trusted.", "", "security.", "system.", "system.richacl"];

/// An access list as it is given to programs. On the disk, only entries for one user or one group have a number.
fn access_list(b: &[u8]) -> Option<Vec<u8>> {
    if n32(b, 0) != 1 {
        return None;
    }
    let (mut at, mut out) = (4, alloc::vec![2, 0, 0, 0]);
    while at < b.len() {
        let e = b.get(at..at + 4)?;
        out.extend_from_slice(e);
        at += 4;
        if matches!(n16(e, 0), 2 | 8) {
            out.extend_from_slice(b.get(at..at + 4)?);
            at += 4;
        } else {
            out.extend([0xff; 4]);
        }
    }
    Some(out)
}

/// The value that has the inode `number` for itself, if it isn't too long.
fn far(f: &File, sb: &Sb, number: u64, size: u64) -> Result<Option<Vec<u8>>, Miss> {
    let Some(i) = Inode::read(f, sb, number)?.filter(|i| i.size() == size) else { return Ok(None) };
    let (mut m, mut files, mut maps) = (Map::new(&i, sb), Taken::default(), Taken::default());
    while !m.follow(f, sb, &mut Used { files: &mut files, maps: &mut maps, free: false })? {}
    cut_pieces(&mut m.pieces, size);
    let mut out = Vec::new();
    for p in &m.pieces {
        match p {
            Piece::Disk(at, n) => out.extend_from_slice(f.get(*at, *n)?),
            Piece::Zeros(n) => out.resize(out.len() + *n as usize, 0),
        }
    }
    Ok((out.len() as u64 == size).then_some(out))
}

/// The attributes in `b`, whose entries begin at `at`; the places of the values are counted from `base`. False if something is wrong.
fn read(f: &File, sb: &Sb, b: &[u8], mut at: usize, base: usize, out: &mut Vec<(Vec<u8>, Say)>) -> Result<bool, Miss> {
    while b.len() >= at + 4 && n32(b, at) != 0 {
        let Some(e) = b.get(at..at + 16) else { return Ok(false) };
        let (len, index, from, inode, size) = (usize::from(e[0]), usize::from(e[1]), base + n16(e, 2) as usize, n32(e, 4), n32(e, 8));
        let Some(name) = b.get(at + 16..at + 16 + len) else { return Ok(false) };
        at += (16 + len + 3) & !3;
        // The rest of a small file.
        if index == 7 && name == b"data" {
            continue;
        }
        let name = [PREFIXES.get(index).unwrap_or(&"").as_bytes(), name].concat();
        let own = |v: Vec<u8>| Say::Bytes(if matches!(index, 2 | 3) { access_list(&v).unwrap_or(v) } else { v });
        let value = if size > LONGEST {
            Some(Say::Int(size))
        } else if inode != 0 {
            match far(f, sb, inode, size) {
                Err(Miss::Need) => return Err(Miss::Need),
                v => v.unwrap_or(None).map(own),
            }
        } else {
            b.get(from..from + size as usize).map(|v| own(v.to_vec()))
        };
        let Some(value) = value else { return Ok(false) };
        if !out.iter().any(|(n, _)| *n == name) {
            out.push((name, value));
        }
    }
    Ok(true)
}

/// All attributes of a file, sorted by name, and whether they are right.
pub fn attributes(f: &File, sb: &Sb, i: &Inode) -> Result<(Vec<(Vec<u8>, Say)>, bool), Miss> {
    let (mut out, mut right) = (Vec::new(), true);
    let start = i.body();
    if start + 4 <= i.b.len() && n32(i.b, start) == MAGIC {
        right = read(f, sb, i.b, start + 4, start + 4, &mut out)?;
    }
    let block = i.attribute_block(sb);
    if block != 0 {
        let b = match f.around(sb.over.at(block.saturating_mul(sb.block), sb.block), sb.block) {
            Err(Miss::Cut) => return Ok((out, false)),
            b => b?,
        };
        let sum = || u64::from(crc(sb.seed, &[&block.to_le_bytes(), &b[..16], &[0; 4], &b[20..]])) == n32(b, 16);
        right &= n32(b, 0) == MAGIC && (!sb.checksums() || sum()) && read(f, sb, b, 32, 0, &mut out)?;
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok((out, right))
}
