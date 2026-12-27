//! The judge step: files between foreign bytes, cut at every byte, and damaged.

use pparse_plugin_rar::Rar;
use pparse_sdk::msg::hunt::End;
use pparse_sdk::trial::{buried, cuts, damaged};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/../../../fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

#[test]
fn archives() {
    for name in ["rar4.rar", "rar4_odd.rar", "rar5.rar", "rar5_odd.rar", "rar5_one.rar"] {
        let data = fixture(name);
        let place = data.windows(6).position(|w| w == b"Rar!\x1a\x07").unwrap();
        let f = buried::<Rar>(&data, "magic-0", place, 500).unwrap();
        println!("{name}: {} bytes, {f:?}", data.len());
        assert_eq!(f.start, place as i64, "{name}");
        if f.end == End::Exact {
            assert!(f.start as u64 + f.length <= data.len() as u64, "{name}");
        }
    }
    for name in ["rar4.rar", "rar5.rar", "rar5_one.rar"] {
        let data = fixture(name);
        let f = buried::<Rar>(&data, "magic-0", 0, 500).unwrap();
        assert_eq!((f.length, f.end, f.evidence.as_str()), (data.len() as u64, End::Exact, "blocks end-block"), "{name}");
        assert!(cuts::<Rar>(&data, "magic-0", 0) <= 9, "{name}");
    }
}

#[test]
fn a_first_block_that_is_wrong() {
    let mut data = fixture("rar5.rar");
    data[9] ^= 1;
    assert!(buried::<Rar>(&data, "magic-0", 0, 500).is_none());
}

#[test]
fn any_bytes() {
    // `PPARSE_FUZZ_SECONDS` makes it go on for longer, with other data each time.
    let seconds = std::env::var("PPARSE_FUZZ_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    let began = std::time::Instant::now();
    let seed = if seconds > 0 { u64::from(std::process::id()) << 20 } else { 0x9e3779b97f4a7c15 };
    for (whole, place) in [(fixture("rar4.rar"), 0), (fixture("rar5.rar"), 0)] {
        damaged::<Rar>(&whole, &[place], seed, |round| round < 20_000 || began.elapsed().as_secs() < seconds);
    }
}
