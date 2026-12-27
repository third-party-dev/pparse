//! The judge step: files between foreign bytes, cut at every byte, and damaged.

use pparse_plugin_numpy::Numpy;
use pparse_sdk::msg::hunt::End;
use pparse_sdk::trial::{buried, cuts, damaged};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/../../../fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

#[test]
fn arrays() {
    for name in ["matrix.npy", "records.npy"] {
        let data = fixture(name);
        for behind in [0, 1, 500] {
            let f = buried::<Numpy>(&data, "magic-0", 0, behind).unwrap();
            assert_eq!((f.start, f.length, f.end, f.evidence.as_str()), (0, data.len() as u64, End::Claimed, "header"), "{name}");
        }
        assert!(cuts::<Numpy>(&data, "magic-0", 0) <= 14, "{name}");
    }
    // Cut in its header, and something else follows.
    let f = buried::<Numpy>(&[&fixture("matrix.npy")[..70], &[0x55; 500]].concat(), "magic-0", 0, 0).unwrap();
    assert_eq!((f.end, f.checked, f.evidence.as_str()), (End::Open, 20, "header damaged"));
    // The end of objects is that of their pickle.
    let f = buried::<Numpy>(&fixture("objects.npy"), "magic-0", 0, 500).unwrap();
    assert_eq!(f.end, End::Open);
}

#[test]
fn a_shape_that_is_too_large() {
    let header = |shape: &str| {
        let h = format!("{{'descr': '<f4', 'fortran_order': False, 'shape': {shape}, }}\n");
        [&b"\x93NUMPY\x01\0"[..], &(h.len() as u16).to_le_bytes(), h.as_bytes()].concat()
    };
    assert_eq!(buried::<Numpy>(&header("(2,)"), "magic-0", 0, 500).unwrap().length, header("(2,)").len() as u64 + 8);
    assert!(buried::<Numpy>(&header("(9223372036854775807, 9)"), "magic-0", 0, 500).is_none());
    // A type that nobody knows has no size: where the file ends says nothing.
    let h = "{'descr': [('a', '(V6')], 'fortran_order': False, 'shape': (2,), }\n";
    let data = [&b"\x93NUMPY\x01\0"[..], &(h.len() as u16).to_le_bytes(), h.as_bytes(), &[0; 12]].concat();
    let f = buried::<Numpy>(&data, "magic-0", 0, 0).unwrap();
    assert_eq!((f.end, f.evidence.as_str()), (End::Open, "header no-end"));
    // Objects without a pickle: one letter of the type was changed.
    let mut data = fixture("matrix.npy");
    let at = data.windows(4).position(|w| w == b"'<f8" || w == b"'<f4" || w == b"'>f4" || w == b"'>f8").unwrap();
    data[at + 2] = b'O';
    assert_eq!(buried::<Numpy>(&data, "magic-0", 0, 0).unwrap().evidence, "header no-end");
    // It can be, but is not all here.
    let f = buried::<Numpy>(&header("(1099511627776,)"), "magic-0", 0, 500).unwrap();
    assert_eq!((f.end, f.evidence.as_str()), (End::Claimed, "header cut"));
}

#[test]
fn any_bytes() {
    // `PPARSE_FUZZ_SECONDS` makes it go on for longer, with other data each time.
    let seconds = std::env::var("PPARSE_FUZZ_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    let began = std::time::Instant::now();
    let seed = if seconds > 0 { u64::from(std::process::id()) << 20 } else { 0x9e3779b97f4a7c15 };
    for (whole, place) in [(fixture("matrix.npy"), 0), (fixture("records.npy"), 0)] {
        damaged::<Numpy>(&whole, &[place], seed, |round| round < 20_000 || began.elapsed().as_secs() < seconds);
    }
}
