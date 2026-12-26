//! Which native plugins a PE or Mach-O library exports, in safe code and without loading it (for ELF: elf.rs). Compiled on every system, so
//! that it is tested on every system.

const PREFIX: &str = "pparse_plugin_v1_";

/// The endings of native plugins: Linux, Windows, macOS.
pub(crate) const NATIVE: [&str; 3] = [".so", ".dll", ".dylib"];
/// The one of this system.
pub(crate) const OWN: &str = if cfg!(windows) {
    ".dll"
} else if cfg!(target_os = "macos") {
    ".dylib"
} else {
    ".so"
};

/// Why a file is not a library that this host can load.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// Another kind of file, or a damaged one.
    Not(&'static str),
    /// For another processor.
    #[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
    Machine { file: u32, host: u32 },
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

fn text(b: &[u8], at: usize) -> Option<&str> {
    let tail = b.get(at..)?;
    std::str::from_utf8(&tail[..tail.iter().position(|c| *c == 0)?]).ok()
}

fn sorted(mut ids: Vec<String>) -> Vec<String> {
    ids.sort();
    ids.dedup();
    ids
}

/// IMAGE_FILE_MACHINE_*
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const PE_HOST: u32 = if cfg!(target_arch = "aarch64") { 0xaa64 } else { 0x8664 };
/// CPU_TYPE_*
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) const MACHO_HOST: u32 = if cfg!(target_arch = "aarch64") { 0x0100_000c } else { 0x0100_0007 };

/// The plugin ids that a 64-bit DLL for this machine exports, sorted.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(crate) fn pe_plugin_ids(b: &[u8], machine: u32) -> Result<Vec<String>, Refusal> {
    const NOT: Refusal = Refusal::Not("not a 64-bit DLL");
    const BROKEN: Refusal = Refusal::Not("its export table is damaged");
    let pe = u32_at(b, 0x3c).ok_or(NOT)? as usize;
    if b.get(..2) != Some(b"MZ") || b.get(pe..).and_then(|x| x.get(..4)) != Some(b"PE\0\0") {
        return Err(NOT);
    }
    let field = |at: usize| u16_at(b, pe + at).ok_or(NOT);
    let (file, sections, optional, flags) = (u32::from(field(4)?), usize::from(field(6)?), usize::from(field(20)?), field(22)?);
    if file != machine {
        return Err(Refusal::Machine { file, host: machine });
    }
    // PE32+, and a DLL.
    if field(24)? != 0x20b || flags & 0x2000 == 0 {
        return Err(NOT);
    }
    // Where an address of the loaded library is in the file.
    let place = |rva: u32| {
        (0..sections).find_map(|i| {
            let h = pe + 24 + optional + 40 * i;
            let (address, size, offset) = (u32_at(b, h + 12)?, u32_at(b, h + 16)?, u32_at(b, h + 20)?);
            let within = rva.checked_sub(address).filter(|d| *d < size)?;
            Some(offset as usize + within as usize)
        })
    };
    let exports = if u32_at(b, pe + 24 + 108).ok_or(NOT)? > 0 { u32_at(b, pe + 24 + 112).ok_or(NOT)? } else { 0 };
    if exports == 0 {
        return Ok(Vec::new());
    }
    let find = || {
        let table = place(exports)?;
        let (count, names) = (u32_at(b, table + 24)? as usize, u32_at(b, table + 32)?);
        if count == 0 {
            return Some(Vec::new());
        }
        let names = place(names)?;
        b.get(names..names.checked_add(4 * count)?)?;
        let mut ids = Vec::new();
        for i in 0..count {
            if let Some(id) = text(b, place(u32_at(b, names + 4 * i)?)?).and_then(|s| s.strip_prefix(PREFIX)) {
                ids.push(id.to_string());
            }
        }
        Some(ids)
    };
    find().map(sorted).ok_or(BROKEN)
}

/// The plugin ids that a 64-bit Mach-O library exports for this processor, sorted. A file for several processors has a library for each.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub(crate) fn macho_plugin_ids(b: &[u8], machine: u32) -> Result<Vec<String>, Refusal> {
    const NOT: Refusal = Refusal::Not("not a 64-bit Mach-O library");
    const BROKEN: Refusal = Refusal::Not("its symbol table is damaged");
    let big = |at: usize| u32_at(b, at).map(u32::from_be);
    let magic = big(0).ok_or(NOT)?;
    let mut b = b;
    if magic == 0xcafe_babe || magic == 0xcafe_babf {
        // Entries of 20 bytes, or of 32 with offsets and sizes of 8.
        let (wide, count) = (magic == 0xcafe_babf, big(4).ok_or(NOT)?);
        let size = if wide { 32 } else { 20 };
        let mut first = None;
        let mut own = None;
        for i in 0..count.min(64) as usize {
            let at = 8 + size * i;
            let cpu = big(at).ok_or(NOT)?;
            first = first.or(Some(cpu));
            if cpu == machine {
                let n = |k: usize| if wide { Some((u64::from(big(at + 8 * k)?) << 32) | u64::from(big(at + 8 * k + 4)?)) } else { big(at + 4 + 4 * k).map(u64::from) };
                own = n(1).zip(n(2));
                break;
            }
        }
        let Some((offset, size)) = own else {
            return Err(first.map_or(NOT, |file| Refusal::Machine { file, host: machine }));
        };
        let start = usize::try_from(offset).map_err(|_| NOT)?;
        let end = usize::try_from(size).ok().and_then(|n| start.checked_add(n)).ok_or(NOT)?;
        b = b.get(start..end).ok_or(NOT)?;
    }
    if u32_at(b, 0) != Some(0xfeed_facf) {
        return Err(NOT);
    }
    let file = u32_at(b, 4).ok_or(NOT)?;
    if file != machine {
        return Err(Refusal::Machine { file, host: machine });
    }
    // MH_DYLIB or MH_BUNDLE.
    if !matches!(u32_at(b, 12), Some(6 | 8)) {
        return Err(NOT);
    }
    let find = || {
        let mut ids = Vec::new();
        let mut at = 32usize;
        for _ in 0..u32_at(b, 16)? {
            let (command, size) = (u32_at(b, at)?, u32_at(b, at + 4)? as usize);
            if size < 8 {
                return None;
            }
            // LC_SYMTAB: entries of 16 bytes (name, type, section, description, value).
            if command == 2 {
                let n = |k: usize| u32_at(b, at + 8 + 4 * k).map(|x| x as usize);
                let (symbols, count, strings, length) = (n(0)?, n(1)?, n(2)?, n(3)?);
                let strings = b.get(strings..strings.checked_add(length)?)?;
                for s in b.get(symbols..symbols.checked_add(count.checked_mul(16)?)?)?.chunks_exact(16) {
                    // External, not private, not for debugging, and defined in a section. C names begin with '_'.
                    if s[4] & 0xf0 == 0 && s[4] & 0x0f == 0x0f {
                        if let Some(id) = text(strings, u32_at(s, 0)? as usize).and_then(|s| s.strip_prefix('_')?.strip_prefix(PREFIX)) {
                            ids.push(id.to_string());
                        }
                    }
                }
            }
            at = at.checked_add(size)?;
        }
        Some(ids)
    };
    find().map(sorted).ok_or(BROKEN)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(b: &mut Vec<u8>, at: usize, bytes: &[u8]) {
        if b.len() < at + bytes.len() {
            b.resize(at + bytes.len(), 0);
        }
        b[at..at + bytes.len()].copy_from_slice(bytes);
    }

    fn words(b: &mut Vec<u8>, at: usize, words: &[u32]) {
        words.iter().enumerate().for_each(|(i, w)| put(b, at + 4 * i, &w.to_le_bytes()));
    }

    /// A DLL with one section at 0x1000, in the file at 0x200.
    fn dll() -> Vec<u8> {
        let mut b = Vec::new();
        put(&mut b, 0, b"MZ");
        words(&mut b, 0x3c, &[0x40]);
        put(&mut b, 0x40, b"PE\0\0\x64\x86\x01\0");
        put(&mut b, 0x40 + 20, &[240, 0, 0, 0x20, 0x0b, 2]);
        words(&mut b, 0x40 + 24 + 108, &[16, 0x1000, 40]);
        words(&mut b, 0x40 + 24 + 240 + 8, &[0x1000, 0x1000, 0x200, 0x200]);
        words(&mut b, 0x200 + 24, &[2, 0, 0x1030]);
        words(&mut b, 0x230, &[0x1040, 0x1050]);
        put(&mut b, 0x240, b"other\0");
        put(&mut b, 0x250, b"pparse_plugin_v1_json\0");
        b.resize(0x400, 0);
        b
    }

    fn dylib(cpu: u32) -> Vec<u8> {
        let mut b = Vec::new();
        words(&mut b, 0, &[0xfeed_facf, cpu, 0, 6, 2, 40, 0, 0]);
        words(&mut b, 32, &[0x1b, 16, 0, 0]);
        words(&mut b, 48, &[2, 24, 80, 3, 128, 64]);
        for (i, (name, kind)) in [(1u32, 0x0fu8), (30, 0x01), (30, 0x1f)].iter().enumerate() {
            words(&mut b, 80 + 16 * i, &[*name]);
            put(&mut b, 84 + 16 * i, &[*kind]);
        }
        put(&mut b, 129, b"_pparse_plugin_v1_json\0");
        put(&mut b, 158, b"_pparse_plugin_v1_imported\0");
        b.resize(192, 0);
        b
    }

    #[test]
    fn exports_of_a_dll() {
        let b = dll();
        assert_eq!(pe_plugin_ids(&b, 0x8664), Ok(vec!["json".to_string()]));
        assert_eq!(pe_plugin_ids(&b, 0xaa64), Err(Refusal::Machine { file: 0x8664, host: 0xaa64 }));
        for n in 0..b.len() {
            let _ = pe_plugin_ids(&b[..n], 0x8664);
        }
        assert!(pe_plugin_ids(b"\x7fELF", 0x8664).is_err());
    }

    /// Libraries that a linker made: `PPARSE_LIBRARIES=DIR` with those of x86-64 Windows and Apple silicon.
    #[test]
    fn exports_of_real_libraries() {
        let Some(dir) = std::env::var_os("PPARSE_LIBRARIES") else { return };
        let mut seen = 0;
        for f in std::fs::read_dir(dir).unwrap() {
            let path = f.unwrap().path();
            let (name, bytes) = (path.file_stem().unwrap().to_str().unwrap().to_string(), std::fs::read(&path).unwrap());
            let ids = match path.extension().and_then(|e| e.to_str()) {
                Some("dll") => pe_plugin_ids(&bytes, 0x8664),
                Some("dylib") => macho_plugin_ids(&bytes, 0x0100_000c),
                _ => continue,
            };
            assert_eq!(ids, Ok(vec![name.split("plugin_").last().unwrap().to_string()]), "{name}");
            seen += 1;
        }
        assert!(seen > 0);
    }

    #[test]
    fn exports_of_a_dylib() {
        let (x86, arm) = (0x0100_0007, 0x0100_000c);
        assert_eq!(macho_plugin_ids(&dylib(arm), arm), Ok(vec!["json".to_string()]));
        assert_eq!(macho_plugin_ids(&dylib(arm), x86), Err(Refusal::Machine { file: arm, host: x86 }));
        let mut fat = Vec::new();
        for (i, w) in [0xcafe_babeu32, 2, x86, 3, 4096, 192, 12, arm, 0, 8192, 192, 14].iter().enumerate() {
            put(&mut fat, 4 * i, &w.to_be_bytes());
        }
        put(&mut fat, 4096, &dylib(x86));
        put(&mut fat, 8192, &dylib(arm));
        for cpu in [x86, arm] {
            assert_eq!(macho_plugin_ids(&fat, cpu), Ok(vec!["json".to_string()]));
        }
        assert_eq!(macho_plugin_ids(&fat, 1), Err(Refusal::Machine { file: x86, host: 1 }));
        for n in 0..192 {
            let _ = macho_plugin_ids(&dylib(arm)[..n], arm);
        }
    }
}
