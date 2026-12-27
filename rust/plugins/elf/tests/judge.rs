//! The judge step: files between foreign bytes, cut at every byte, and damaged.

use pparse_plugin_elf::Elf;
use pparse_sdk::msg::hunt::End;
use pparse_sdk::trial::{buried, cuts, damaged, plain};

fn all() -> Vec<(String, Vec<u8>)> {
    let files = std::fs::read_dir(format!("{}/../../../fixtures/elf", env!("CARGO_MANIFEST_DIR"))).unwrap().map(|e| e.unwrap());
    files.map(|e| plain(e.file_name().to_str().unwrap(), std::fs::read(e.path()).unwrap())).filter(|(_, d)| d.starts_with(b"\x7fELF")).collect()
}

#[test]
fn programs() {
    let all = all();
    for (name, data) in &all {
        let f = buried::<Elf>(data, "ident", 0, 500).unwrap();
        println!("{name}: {} bytes, {f:?}", data.len());
        assert_eq!((f.start, f.length, f.end), (0, data.len() as u64, End::Claimed), "{name}");
        assert!(cuts::<Elf>(&data[..data.len().min(3000)], "ident", 0) <= 7, "{name}");
    }
    assert!(all.len() > 2);
}

#[test]
fn any_bytes() {
    // `PPARSE_FUZZ_SECONDS` makes it go on for longer, with other data each time.
    let seconds = std::env::var("PPARSE_FUZZ_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    let began = std::time::Instant::now();
    let seed = if seconds > 0 { u64::from(std::process::id()) << 20 } else { 0x9e3779b97f4a7c15 };
    for (_, whole) in all().into_iter().take(3) {
        damaged::<Elf>(&whole, &[0], seed, |round| round < 20_000 || began.elapsed().as_secs() < seconds);
    }
}
