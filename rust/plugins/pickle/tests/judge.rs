//! The judge step: files between foreign bytes, cut at every byte, and damaged.

use pparse_plugin_pickle::Pickle;
use pparse_sdk::msg::hunt::End;
use pparse_sdk::trial::{buried, cuts, damaged};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/../../../fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

#[test]
fn streams() {
    for (name, tag, variant) in [("sample-p2.pkl", "proto2", "protocol-2"), ("sample-p4.pkl", "framed", "protocol-4"), ("sample-p5.pkl", "framed", "protocol-5")] {
        let data = fixture(name);
        for behind in [0, 1, 500] {
            let f = buried::<Pickle>(&data, tag, 0, behind).unwrap();
            assert_eq!((f.start, f.length, f.end, f.evidence.as_str(), f.variant.as_deref()), (0, data.len() as u64, End::Exact, "opcodes stop", Some(variant)), "{name}");
        }
        assert!(cuts::<Pickle>(&data, tag, 0) <= 16, "{name}");
    }
    // Cut, and a STOP in what follows.
    let f = buried::<Pickle>(&[&fixture("list100k.pkl")[..300], b"."].concat(), "proto2", 0, 500).unwrap();
    assert_eq!(f.end, End::Open);
    // More opcodes than a judge reads: the parser finds the end.
    let f = buried::<Pickle>(&fixture("list100k.pkl"), "proto2", 0, 500).unwrap();
    assert_eq!((f.end, f.evidence.as_str()), (End::Open, "opcodes"));
}

#[test]
fn lengths_that_are_not_there() {
    // PROTO 2, two opcodes, then a text of 4 GiB; and with protocol 4, bytes of 2^63.
    let f = buried::<Pickle>(b"\x80\x02]((X\xff\xff\xff\xffabc", "proto2", 0, 500).unwrap();
    // What the text would cover was not looked at, so another pickle can be there.
    assert_eq!((f.end, f.checked, f.evidence.as_str()), (End::Claimed, 10, "opcodes cut"));
    let huge = b"\x80\x04\x95\x20\0\0\0\0\0\0\0](\x8e\xff\xff\xff\xff\xff\xff\xff\x7f";
    buried::<Pickle>(huge, "framed", 0, 500);
}

#[test]
fn chance() {
    // The first opcodes fit, and then nothing does.
    assert!(buried::<Pickle>(b"\x80\x02}\xfe\xfe\xfe", "proto2", 0, 500).is_none());
    // Bytes of protocol 3 in one of protocol 2, a number that has no end, and a long text right at the start.
    assert!(buried::<Pickle>(b"\x80\x02B\x05\0\0\0abcdeN\x86.", "proto2", 0, 500).is_none());
    assert!(buried::<Pickle>(&[&b"\x80\x02I"[..], &[b'7'; 200_000]].concat(), "proto2", 0, 500).is_none());
    assert!(buried::<Pickle>(b"\x80\x02X\xff\xff\xff\xffabc", "proto2", 0, 500).is_none());
    // STOP with nothing to return.
    assert!(buried::<Pickle>(b"\x80\x02(1.", "proto2", 0, 500).is_none());
}

#[test]
fn any_bytes() {
    // `PPARSE_FUZZ_SECONDS` makes it go on for longer, with other data each time.
    let seconds = std::env::var("PPARSE_FUZZ_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    let began = std::time::Instant::now();
    let seed = if seconds > 0 { u64::from(std::process::id()) << 20 } else { 0x9e3779b97f4a7c15 };
    for (whole, place) in [(fixture("sample-p2.pkl"), 0), (fixture("sample-p5.pkl"), 0)] {
        damaged::<Pickle>(&whole, &[place], seed, |round| round < 20_000 || began.elapsed().as_secs() < seconds);
    }
}
