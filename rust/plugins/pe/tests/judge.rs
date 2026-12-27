//! The judge step: files between foreign bytes, cut at every byte, and damaged.

use pparse_plugin_pe::Pe;
use pparse_sdk::msg::hunt::End;
use pparse_sdk::trial::{buried, cuts, damaged, plain};

fn programs() -> Vec<(String, Vec<u8>, usize)> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(format!("{}/../../../fixtures/pe", env!("CARGO_MANIFEST_DIR"))).unwrap() {
        let entry = entry.unwrap();
        let (name, data) = plain(entry.file_name().to_str().unwrap(), std::fs::read(entry.path()).unwrap());
        if data.starts_with(b"MZ") {
            let place = u32::from_le_bytes(data[60..64].try_into().unwrap()) as usize;
            out.push((name, data, place));
        }
    }
    assert!(!out.is_empty());
    out
}

#[test]
fn headers() {
    for (name, data, place) in programs() {
        for behind in [0, 1, 500] {
            let f = buried::<Pe>(&data, "header", place, behind).unwrap();
            assert_eq!((f.start, f.length, f.end, f.evidence.as_str()), (0, data.len() as u64, End::Claimed, "header sections"), "{name}");
        }
        assert!(cuts::<Pe>(&data[..data.len().min(3000)], "header", place) <= place + 8, "{name}");
        let mut bad = data.clone();
        bad[60] ^= 1;
        assert!(buried::<Pe>(&bad, "header", place, 500).is_none(), "{name}");
    }
}

#[test]
fn any_bytes() {
    // `PPARSE_FUZZ_SECONDS` makes it go on for longer, with other data each time.
    let seconds = std::env::var("PPARSE_FUZZ_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    let began = std::time::Instant::now();
    let seed = if seconds > 0 { u64::from(std::process::id()) << 20 } else { 0x9e3779b97f4a7c15 };
    for (_, whole, place) in programs().into_iter().take(3) {
        damaged::<Pe>(&whole, &[place], seed, |round| round < 20_000 || began.elapsed().as_secs() < seconds);
    }
}
