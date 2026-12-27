//! The judge step: files between foreign bytes, cut at every byte, and damaged.

use pparse_plugin_elf::Elf;
use pparse_sdk::msg::hunt::End;
use pparse_sdk::trial::{buried, cuts, damaged};

#[test]
fn programs() {
    let mut all = 0;
    for entry in std::fs::read_dir(format!("{}/../../../fixtures/elf", env!("CARGO_MANIFEST_DIR"))).unwrap() {
        let path = entry.unwrap().path();
        let data = std::fs::read(&path).unwrap();
        if !data.starts_with(b"\x7fELF") {
            continue;
        }
        all += 1;
        let f = buried::<Elf>(&data, "ident", 0, 500).unwrap();
        println!("{}: {} bytes, {f:?}", path.display(), data.len());
        assert_eq!((f.start, f.length, f.end), (0, data.len() as u64, End::Claimed), "{}", path.display());
        assert!(cuts::<Elf>(&data[..data.len().min(3000)], "ident", 0) <= 7, "{}", path.display());
    }
    assert!(all > 2);
}

#[test]
fn any_bytes() {
    // `PPARSE_FUZZ_SECONDS` makes it go on for longer, with other data each time.
    let seconds = std::env::var("PPARSE_FUZZ_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    let began = std::time::Instant::now();
    let seed = if seconds > 0 { u64::from(std::process::id()) << 20 } else { 0x9e3779b97f4a7c15 };
    for (whole, place) in std::fs::read_dir(format!("{}/../../../fixtures/elf", env!("CARGO_MANIFEST_DIR"))).unwrap().map(|e| std::fs::read(e.unwrap().path()).unwrap()).filter(|d| d.starts_with(b"\x7fELF")).map(|d| (d, 0)).take(3) {
        damaged::<Elf>(&whole, &[place], seed, |round| round < 20_000 || began.elapsed().as_secs() < seconds);
    }
}
