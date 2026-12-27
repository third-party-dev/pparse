//! The judge step: files between foreign bytes, cut at every byte, and damaged.

use pparse_plugin_sevenzip::SevenZip;
use pparse_sdk::msg::hunt::End;
use pparse_sdk::trial::{buried, cuts, damaged};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/../../../fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

#[test]
fn archives() {
    for name in ["files.7z", "ppmd.7z"] {
        let data = fixture(name);
        for behind in [0, 1, 500] {
            let f = buried::<SevenZip>(&data, "magic-0", 0, behind).unwrap();
            assert_eq!((f.start, f.length, f.end, f.evidence.as_str()), (0, data.len() as u64, End::Exact, "start-header end-header"), "{name}");
        }
        assert!(cuts::<SevenZip>(&data, "magic-0", 0) <= 7, "{name}");
        let mut bad = data.clone();
        *bad.last_mut().unwrap() ^= 1;
        let f = buried::<SevenZip>(&bad, "magic-0", 0, 500).unwrap();
        assert_eq!((f.length, f.end, f.evidence.as_str()), (data.len() as u64, End::Claimed, "start-header damaged"), "{name}");
        bad[12] ^= 1;
        assert!(buried::<SevenZip>(&bad, "magic-0", 0, 500).is_none(), "{name}");
    }
}

#[test]
fn any_bytes() {
    // `PPARSE_FUZZ_SECONDS` makes it go on for longer, with other data each time.
    let seconds = std::env::var("PPARSE_FUZZ_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    let began = std::time::Instant::now();
    let seed = if seconds > 0 { u64::from(std::process::id()) << 20 } else { 0x9e3779b97f4a7c15 };
    for (whole, place) in [(fixture("files.7z"), 0), (fixture("ppmd.7z"), 0)] {
        damaged::<SevenZip>(&whole, &[place], seed, |round| round < 20_000 || began.elapsed().as_secs() < seconds);
    }
}
