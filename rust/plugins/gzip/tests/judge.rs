//! The judge step: headers between foreign bytes, and what is none.

use pparse_plugin_gzip::Gzip;
use pparse_sdk::cbor::{Limits, Value};
use pparse_sdk::msg::hunt::{Candidate, End, Verdict};
use pparse_sdk::trial;

const FRONT: usize = 1003;

fn fixture() -> Vec<u8> {
    std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../fixtures/single.gz")).unwrap()
}

fn buried(data: &[u8], behind: usize) -> Vec<u8> {
    [vec![0x55; FRONT], data.to_vec(), vec![0x55; behind]].concat()
}

fn judge(data: &[u8], at: usize) -> Vec<u8> {
    trial::judge::<Gzip>(data, (0, data.len() as u64), &Value::Null, "member", at as u64).unwrap()
}

fn candidate(said: &[u8]) -> Option<Candidate<'_>> {
    match Verdict::decode(said, &Limits::DEFAULT).unwrap() {
        Verdict::Candidate(c) => Some(c),
        _ => None,
    }
}

#[test]
fn a_member() {
    let gz = fixture();
    let data = buried(&gz, 50);
    let said = judge(&data, FRONT);
    let c = candidate(&said).unwrap();
    // The end is found by who decodes it.
    assert_eq!((c.start, c.length, c.end, c.part), (FRONT as u64, (data.len() - FRONT) as u64, End::Open, false));
    assert_eq!(c.evidence, ["header", "block"]);
    assert!(c.checked >= 10 && c.checked < gz.len() as u64);
}

#[test]
fn cut() {
    let gz = fixture();
    for to in 3..gz.len() {
        let said = judge(&buried(&gz[..to], 0), FRONT);
        let c = candidate(&said).unwrap_or_else(|| panic!("{to}"));
        assert!(c.evidence == ["header", "cut"] || c.evidence == ["header", "block"], "{to}");
    }
}

/// The mark is there, and what follows makes no sense.
#[test]
fn chance() {
    let gz = |flags: u8, more: &[u8]| [&[0x1f, 0x8b, 8, flags, 0, 0, 0, 0, 0, 3], more].concat();
    let some = |data: &[u8]| candidate(&judge(&buried(data, 5000), FRONT)).is_some();
    assert!(some(&gz(0, &[1, 5, 0, 0xfa, 0xff])), "stored");
    assert!(!some(&gz(0, &[1, 5, 0, 0xfb, 0xff])), "a stored block whose length is not confirmed");
    assert!(!some(&gz(0, &[7])), "a block of the type 3");
    assert!(!some(&gz(0, &[0xf5, 0])), "287 codes for lengths");
    assert!(!some(&gz(0, &[5, 31])), "32 codes for distances");
    assert!(!some(&gz(2, &[0, 0, 3])), "the checksum of the header");
    assert!(!some(&gz(0x20, &[3])), "a flag that is reserved");
    assert!(!some(&[&[0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 131][..], &[1, 5, 0, 0xfa, 0xff]].concat()), "a system that has no number");
    // A name that does not end in the first 4,096 bytes: program code can look like that.
    let said = judge(&buried(&gz(8, &[b'a'; 5000]), 5000), FRONT);
    assert_eq!(Verdict::decode(&said, &Limits::DEFAULT).unwrap(), Verdict::Undecided("long-header"));
    // At the end of the data it can be a member that is cut.
    assert!(candidate(&judge(&buried(&gz(8, &[b'a'; 50]), 0), FRONT)).is_some());
}

#[test]
fn any_bytes() {
    // `PPARSE_FUZZ_SECONDS` makes it go on for longer, with other data each time.
    let seconds = std::env::var("PPARSE_FUZZ_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    let began = std::time::Instant::now();
    let seed = if seconds > 0 { u64::from(std::process::id()) << 20 } else { 0x9e3779b97f4a7c15 };
    trial::damaged::<Gzip>(&buried(&fixture(), 100), &[FRONT], seed, |round| round < 20_000 || began.elapsed().as_secs() < seconds);
}
