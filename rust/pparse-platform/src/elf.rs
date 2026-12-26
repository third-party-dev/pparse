//! Reading the exported plugin entry symbols of an ELF64 little-endian shared object, in safe
//! code and without loading it. Discovery uses this to learn a library's plugin id.

const PREFIX: &str = "pparse_plugin_v1_";

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

/// A section header's (type, link), without touching its contents (a NOBITS section has none in the file).
fn header(b: &[u8], shoff: usize, entsize: usize, index: usize) -> Option<(u32, u32)> {
    let h = shoff.checked_add(index.checked_mul(entsize)?)?;
    Some((u32_at(b, h + 4)?, u32_at(b, h + 40)?))
}

/// A section's file bytes.
fn contents(b: &[u8], shoff: usize, entsize: usize, index: usize) -> Option<&[u8]> {
    let h = shoff.checked_add(index.checked_mul(entsize)?)?;
    let (off, size) = (usize::try_from(u64_at(b, h + 24)?).ok()?, usize::try_from(u64_at(b, h + 32)?).ok()?);
    b.get(off..off.checked_add(size)?)
}

/// The plugin ids whose `pparse_plugin_v1_<id>` symbol the library defines, sorted. `None` if
/// the bytes are not an ELF64 little-endian file with a dynamic symbol table.
pub(crate) fn plugin_ids(bytes: &[u8]) -> Option<Vec<String>> {
    if bytes.get(..4)? != b"\x7fELF" || *bytes.get(4)? != 2 || *bytes.get(5)? != 1 {
        return None;
    }
    let shoff = usize::try_from(u64_at(bytes, 0x28)?).ok()?;
    let entsize = usize::from(u16_at(bytes, 0x3a)?);
    let count = usize::from(u16_at(bytes, 0x3c)?);
    if entsize < 64 {
        return None;
    }
    let mut ids = Vec::new();
    for i in 0..count {
        let (kind, link) = header(bytes, shoff, entsize, i)?;
        if kind != 11 {
            continue; // SHT_DYNSYM
        }
        let symbols = contents(bytes, shoff, entsize, i)?;
        let strings = contents(bytes, shoff, entsize, link as usize)?;
        for sym in symbols.chunks_exact(24) {
            let (name, shndx) = (u32_at(sym, 0)? as usize, u16_at(sym, 6)?);
            if shndx == 0 {
                continue; // undefined: imported, not defined here
            }
            let tail = strings.get(name..)?;
            let end = tail.iter().position(|&c| c == 0)?;
            if let Ok(s) = std::str::from_utf8(&tail[..end]) {
                if let Some(id) = s.strip_prefix(PREFIX) {
                    ids.push(id.to_string());
                }
            }
        }
    }
    ids.sort();
    ids.dedup();
    Some(ids)
}
