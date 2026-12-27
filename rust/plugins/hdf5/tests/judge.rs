//! The judge step: files between foreign bytes, cut at every byte, and damaged.

use pparse_plugin_hdf5::Hdf5;
use pparse_sdk::msg::hunt::End;
use pparse_sdk::trial::{buried, cuts, damaged};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/../../../fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

#[test]
fn files() {
    // Superblocks 0, 2 and 3, and one behind a user block.
    for (name, place) in [("compact.h5", 0), ("earliest.h5", 0), ("new-latest.h5", 0), ("dense-v110.h5", 0), ("userblock.h5", 512)] {
        let data = fixture(name);
        assert_eq!(&data[place..place + 4], b"\x89HDF", "{name}");
        for behind in [0, 1, 500] {
            let f = buried::<Hdf5>(&data, "magic-0", place, behind).unwrap();
            assert_eq!((f.start, f.length, f.end), (0, data.len() as u64, End::Claimed), "{name}: {f:?}");
        }
        let head = &data[..data.len().min(4000)];
        assert!(cuts::<Hdf5>(head, "magic-0", place) <= place + 100, "{name}");
    }
}

#[test]
fn any_bytes() {
    // `PPARSE_FUZZ_SECONDS` makes it go on for longer, with other data each time.
    let seconds = std::env::var("PPARSE_FUZZ_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    let began = std::time::Instant::now();
    let seed = if seconds > 0 { u64::from(std::process::id()) << 20 } else { 0x9e3779b97f4a7c15 };
    for (whole, place) in [(fixture("earliest.h5"), 0), (fixture("userblock.h5"), 512)] {
        damaged::<Hdf5>(&whole, &[place], seed, |round| round < 20_000 || began.elapsed().as_secs() < seconds);
    }
}
