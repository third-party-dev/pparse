//! The judge step: files between foreign bytes, cut at every byte, and damaged.

use pparse_plugin_stream::Stream;
use pparse_sdk::msg::hunt::End;
use pparse_sdk::trial::{buried, cuts, damaged};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/../../../fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

#[test]
fn headers() {
    for (name, tag, least) in [("text.xz", "xz", 6), ("text.bz2", "bzip2", 10), ("text.lz4", "lz4", 18), ("text.sz", "snappy", 10)] {
        let data = fixture(name);
        let f = buried::<Stream>(&data, tag, 0, 500).unwrap();
        // The parser finds the end.
        assert_eq!((f.start, f.end, f.evidence.as_str()), (0, End::Open, "header"), "{name}");
        assert!(cuts::<Stream>(&data, tag, 0) <= least, "{name}");
    }
    // An empty frame of zstd: one block that is the last, stored, with nothing in it.
    let zstd = b"\x28\xb5\x2f\xfd\x20\0\x01\0\0";
    assert_eq!(buried::<Stream>(zstd, "zstd", 0, 500).unwrap().evidence, "header");
    let empty = b"BZh9\x17\x72\x45\x38\x50\x90\0\0\0\0";
    let f = buried::<Stream>(empty, "bzip2-empty", 0, 500).unwrap();
    assert_eq!((f.length, f.end), (14, End::Exact));
}

#[test]
fn the_mark_and_then_something_else() {
    for (name, tag, at) in [("text.xz", "xz", 8), ("text.bz2", "bzip2", 14), ("text.lz4", "lz4", 6), ("text.sz", "snappy", 13)] {
        let mut data = fixture(name);
        data[at] ^= 0xff;
        assert!(buried::<Stream>(&data, tag, 0, 500).is_none(), "{name}");
    }
    // A kind of block that is not used, and a window of more than 2 GiB.
    for bad in [b"\x28\xb5\x2f\xfd\x20\0\x07\0\0", b"\x28\xb5\x2f\xfd\0\xf8\x01\0\0"] {
        assert!(buried::<Stream>(bad, "zstd", 0, 500).is_none());
    }
}

#[test]
fn any_bytes() {
    // `PPARSE_FUZZ_SECONDS` makes it go on for longer, with other data each time.
    let seconds = std::env::var("PPARSE_FUZZ_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    let began = std::time::Instant::now();
    let seed = if seconds > 0 { u64::from(std::process::id()) << 20 } else { 0x9e3779b97f4a7c15 };
    for (whole, place) in [(fixture("text.xz"), 0), (fixture("text.lz4"), 0), (fixture("text.bz2"), 0)] {
        damaged::<Stream>(&whole, &[place], seed, |round| round < 20_000 || began.elapsed().as_secs() < seconds);
    }
}
