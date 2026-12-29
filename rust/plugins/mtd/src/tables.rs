//! The tables that some makers put on a flash chip: that of the ESP32, Qualcomm's, and RedBoot's directory. A table says where the parts are on the chip. Where the chip begins, if it is somewhere in a larger file, follows from the place of the table itself.

use alloc::vec::Vec;
use pparse_digest::md5;
use pparse_sdk::disk::Say;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::File;

use crate::parts::{Division, Part, b32};

pub const QUALCOMM: &[u8] = &[0xaa, 0x73, 0xee, 0x55, 0xdb, 0xbd, 0x5e, 0xe3];
/// In front of Qualcomm's table, in the page before it.
const MIBIB: &[u8] = &[0xac, 0x9f, 0x56, 0xfe, 0x7a, 0x12, 0x7f, 0xcd];
pub const REDBOOT: &[u8] = b"FIS directory\0";
pub const ESP: &[u8] = &[0xaa, 0x50];
/// With it a program for the ESP32 begins, and so does its boot loader, which is at one of these places.
const PROGRAM: u8 = 0xe9;
const LOADERS: [u64; 3] = [0x1000, 0, 0x2000];
/// The table of the ESP32 has this place on the chip, unless it was built with another, which is a multiple of the sector.
const TABLE: u64 = 0x8000;
const SECTOR: u64 = 0x1000;
const PLACES: u64 = 32;

fn n32(b: &[u8], at: usize) -> u64 {
    b32(b, at).swap_bytes() >> 32
}

fn name(b: &[u8]) -> Option<Vec<u8>> {
    let n = b.iter().position(|c| *c == 0).unwrap_or(b.len());
    (n > 0 && b[..n].iter().all(|c| (32..=126).contains(c))).then(|| b[..n].to_vec())
}

/// The rows at `at`, whether their checksum is right, and how many bytes they have.
fn esp_rows(f: &File, at: u64) -> Result<Option<(Vec<Part>, Option<bool>, u64)>, Miss> {
    let b = f.up_to(at, 0xc00)?;
    let (mut parts, mut sum) = (Vec::new(), None);
    let mut n = 0;
    for r in b.chunks_exact(32) {
        match &r[..2] {
            [0xeb, 0xeb] => {
                sum = Some(md5(&b[..n]) == r[16..]);
                n += 32;
                break;
            }
            [0xff, 0xff] => break,
            ESP => {}
            _ => return Ok(None),
        }
        let (Some(name), offset, size) = (name(&r[12..28]), n32(r, 4), n32(r, 8)) else { return Ok(None) };
        if offset % SECTOR != 0 || size == 0 {
            return Ok(None);
        }
        let word = match (r[2], r[3]) {
            (0, 0) => "factory",
            (0, 0x10..=0x1f) => "ota",
            (0, 0x20) => "test",
            (0, _) => "app",
            (1, 0) => "otadata",
            (1, 1) => "phy",
            (1, 2) => "nvs",
            (1, 3) => "coredump",
            (1, 4) => "nvs_keys",
            (1, 5) => "efuse",
            (1, 0x80) => "esphttpd",
            (1, 0x81) => "fat",
            (1, 0x82) => "spiffs",
            (1, 0x83) => "littlefs",
            _ => "",
        };
        let kind = if word.is_empty() { Say::Ints([u64::from(r[2]), u64::from(r[3])].into()) } else { Say::Word(word) };
        let flags = n32(r, 28);
        parts.push(Part { name, at: offset, size: Some(size), read_only: flags & 2 != 0, encrypted: flags & 1 != 0, kind: Some(kind) });
        n += 32;
    }
    Ok((!parts.is_empty()).then_some((parts, sum, n as u64)))
}

/// The table of an ESP32 at `at`, and where the chip begins, which is `start` if that is known.
pub fn esp(f: &File, at: u64, start: Option<u64>) -> Result<Option<(u64, Division)>, Miss> {
    let Some((parts, sum, length)) = esp_rows(f, at)? else { return Ok(None) };
    // The first part usually follows the table.
    let after = parts.iter().map(|p| p.at).min().unwrap_or(0).saturating_sub(SECTOR);
    let mut starts: Vec<u64> = match start {
        Some(s) => [s].into(),
        None => [TABLE, after].iter().filter_map(|t| at.checked_sub(*t)).collect(),
    };
    starts.dedup();
    let mut heads = Vec::new();
    for s in &starts {
        let loader = LOADERS.iter().map(|l| (true, s + l));
        let programs = parts.iter().filter(|p| matches!(p.kind, Some(Say::Word("factory" | "ota")))).map(|p| (false, s + p.at)).take(8);
        heads.push((*s, loader.chain(programs).map(|(l, at)| (l, f.up_to(at, 4))).collect::<Vec<_>>()));
    }
    let mut found = None;
    for (s, heads) in heads {
        for (is_loader, h) in heads {
            let h = h?;
            if h.first() == Some(&PROGRAM) && found.is_none() {
                // The boot loader says how large the chip is.
                let size = h.get(3).map_or(0, |b| b >> 4);
                found = Some((s, if is_loader && size < 8 { 1u64 << (20 + size) } else { 0 }));
            }
        }
    }
    let found = found.or_else(|| match start {
        Some(s) => Some((s, 0)),
        // Without any program, only a table that proves itself.
        None => at.checked_sub(TABLE).filter(|_| sum == Some(true)).map(|s| (s, 0)),
    });
    let Some((s, chip)) = found else { return Ok(None) };
    Ok(Some((s, Division { device: Vec::new(), parts, source: "esp32", place: (at - s, length), chip })))
}

/// The tables at the places where one can be on a chip.
pub fn esp_tables(f: &File) -> Result<Vec<Division>, Miss> {
    let heads: Vec<_> = (1..=PLACES).map(|i| f.up_to(i * SECTOR, 32)).collect();
    let mut out = Vec::new();
    for (h, i) in heads.into_iter().zip(1..) {
        if h?.starts_with(ESP) {
            out.extend(esp(f, i * SECTOR, Some(0))?.map(|d| d.1));
        }
    }
    Ok(out)
}

/// Qualcomm's table counts in erase blocks, and doesn't say how large they are. But it is itself in the part `0:MIBIB`.
pub fn qualcomm(f: &File, hit: u64, start: Option<u64>) -> Result<Option<(u64, Division)>, Miss> {
    let b = f.up_to(hit, 16 + 48 * 28)?;
    let (version, count) = (n32(b, 8), n32(b, 12) as usize);
    if !(3..=4).contains(&version) || !(1..=48).contains(&count) || b.len() < 16 + count * 28 {
        return Ok(None);
    }
    let mut rows = Vec::new();
    for r in b[16..].chunks_exact(28).take(count) {
        if r[0] == 0 {
            continue;
        }
        let Some(name) = name(&r[..16]) else { return Ok(None) };
        rows.push((name, n32(r, 16), n32(r, 20)));
    }
    let Some((home, blocks)) = rows.iter().find(|r| r.0.to_ascii_uppercase().ends_with(b"MIBIB")).map(|r| (r.1, r.2)) else { return Ok(None) };
    // The page before it says where a block begins.
    let mut page = None;
    if start.is_none() {
        for (n, head) in [0x100, 0x200, 0x800, 0x1000, 0x2000, 0x4000].map(|n| (n, hit.checked_sub(n).map(|at| f.up_to(at, 8)))) {
            if let Some(h) = head
                && h? == MIBIB
            {
                page.get_or_insert(n);
            }
        }
    }
    let mut best: Option<(usize, u64, Division)> = None;
    let mut need = false;
    for size in [64 << 10, 128 << 10, 256 << 10, 512 << 10, 4 << 10u64] {
        let inside = |s: u64| hit >= s && (home * size..(home + blocks) * size).contains(&(hit - s));
        let first = page.and_then(|p| (hit - p).checked_sub(home * size));
        // A chip that begins where the file does is more likely than one that begins somewhere in it.
        for s in start.into_iter().chain(start.is_none().then_some(0)).chain(first).filter(|s| inside(*s)) {
            let parts: Vec<Part> = rows.iter().map(|(n, at, l)| Part { name: n.clone(), at: at * size, size: (*l != 0xffff_ffff).then(|| l * size), ..Part::default() }).collect();
            let d = Division { device: Vec::new(), parts, source: "qualcomm", place: (hit - s, 16 + count as u64 * 28), chip: 0 };
            let chip = f.from(s);
            let marks = match d.marks(&chip) {
                Ok(n) => n * 2,
                Err(Miss::Need) => {
                    need = true;
                    continue;
                }
                Err(e) => return Err(e),
            };
            let score = 1 + marks + usize::from(d.end() == chip.end()) + usize::from(d.end() <= chip.end());
            if best.as_ref().is_none_or(|b| b.0 < score) {
                best = Some((score, s, d));
            }
        }
    }
    if need { Err(Miss::Need) } else { Ok(best.map(|b| (b.1, b.2))) }
}

/// RedBoot's directory has a row of 256 bytes for each image, with its address in memory. The one that the directory has for itself says which address its place on the chip has.
pub fn redboot(f: &File, hit: u64, start: Option<u64>) -> Result<Option<(u64, Division)>, Miss> {
    const ROW: u64 = 256;
    // Back to the first row, which is at the start of a block.
    let back = (hit / ROW).min(32);
    let b = f.up_to(hit - back * ROW, (back + 128) * ROW)?;
    let row = |i: u64| b.get((i * ROW) as usize..(i * ROW + ROW) as usize);
    let named = |i: u64| row(i).is_some_and(|r| name(&r[..16]).is_some() || r[0] == 0xff && r[1] != 0xff);
    let mut first = back;
    while first > 0 && named(first - 1) {
        first -= 1;
    }
    let Some(own) = row(back) else { return Ok(None) };
    // Numbers are in the order of the processor. The directory isn't longer than a few blocks.
    let fits = |n: u64| (ROW..=1 << 20).contains(&n) && n % ROW == 0;
    let big = fits(b32(own, 24)) && !(fits(n32(own, 24)) && n32(own, 24) < b32(own, 24));
    if !big && !fits(n32(own, 24)) {
        return Ok(None);
    }
    let number = |r: &[u8], at| if big { b32(r, at) } else { n32(r, at) };
    let (size, address) = (number(own, 24), number(own, 16));
    let table = hit - (back - first) * ROW;
    let mut rows = Vec::new();
    for i in first..(first + size / ROW).min(back + 128) {
        let Some(r) = row(i).filter(|r| r[..2] != [0xff, 0xff]) else { break };
        // One such byte: the row was deleted.
        if r[0] == 0xff {
            continue;
        }
        let Some(name) = name(&r[..16]) else { break };
        rows.push((name, number(r, 16), number(r, 24)));
    }
    let lowest = rows.iter().map(|r| r.1).min().unwrap_or(address);
    let Some(s) = start.or_else(|| table.checked_sub(address - lowest)) else { return Ok(None) };
    // The address of the first byte of the chip.
    let Some(zero) = address.checked_sub(table - s) else { return Ok(None) };
    let parts: Vec<Part> = rows.into_iter().filter(|r| r.1 >= zero && r.2 > 0).map(|(name, at, n)| Part { name, at: at - zero, size: Some(n), ..Part::default() }).collect();
    let place = (table - s, size);
    Ok((parts.len() > 1).then_some((s, Division { device: Vec::new(), parts, source: "redboot", place, chip: 0 })))
}
