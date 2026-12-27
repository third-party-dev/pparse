//! The judge step: members between foreign bytes, and cut at every byte.

use pparse_plugin_tar::Tar;
use pparse_sdk::cbor::{Limits, Value};
use pparse_sdk::msg::hunt::{Candidate, End, Verdict};
use pparse_sdk::trial;

const FRONT: usize = 1003;

fn fixture() -> Vec<u8> {
    std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../fixtures/ustar.tar")).unwrap()
}

fn buried(data: &[u8], behind: usize) -> Vec<u8> {
    [vec![0x55; FRONT], data.to_vec(), vec![0x55; behind]].concat()
}

fn judge(data: &[u8], at: usize) -> Vec<u8> {
    trial::judge::<Tar>(data, (0, data.len() as u64), &Value::Null, "header", at as u64).unwrap()
}

fn candidate(said: &[u8]) -> Option<Candidate<'_>> {
    match Verdict::decode(said, &Limits::DEFAULT).unwrap() {
        Verdict::Candidate(c) => Some(c),
        _ => None,
    }
}

#[test]
fn members() {
    let data = buried(&fixture(), 500);
    let mark = |n: usize| FRONT + n * 1024 + 257;
    for (n, evidence) in [(0, "next"), (1, "next"), (2, "end-blocks")] {
        let said = judge(&data, mark(n));
        let c = candidate(&said).unwrap();
        assert_eq!((c.start, c.length, c.end, c.part, c.checked), ((FRONT + n * 1024) as u64, (data.len() - FRONT - n * 1024) as u64, End::Open, false, 1024));
        assert_eq!(c.evidence, ["header", evidence]);
    }
}

/// The last member, cut at every byte: `cut` while its data is not all there.
#[test]
fn cut() {
    let tar = fixture();
    for to in 2048 + 262..2048 + 1024 + 1024 {
        let said = judge(&buried(&tar[..to], 0), FRONT + 2048 + 257);
        let c = candidate(&said);
        match to - 2048 {
            ..512 => assert!(c.is_none(), "{to}"),
            512..1024 => assert_eq!(c.map(|c| (c.checked, c.evidence)), Some((512, vec!["header", "cut"])), "{to}"),
            _ => assert_eq!(c.map(|c| (c.checked, c.evidence)), Some((1024, vec!["header"])), "{to}"),
        }
    }
}

#[test]
fn a_checksum_that_is_wrong_and_a_link() {
    let mut tar = fixture();
    tar[3] ^= 1;
    assert!(candidate(&judge(&buried(&tar, 0), FRONT + 257)).is_none());
    // A link has no data, though it may have a size.
    let mut tar = fixture();
    let sum: u32 = u32::from_str_radix(std::str::from_utf8(&tar[148..154]).unwrap(), 8).unwrap() + 1;
    assert_eq!(tar[156], b'0');
    tar[156] = b'1';
    tar[148..154].copy_from_slice(format!("{sum:06o}").as_bytes());
    let said = judge(&buried(&tar, 0), FRONT + 257);
    assert_eq!(candidate(&said).map(|c| (c.checked, c.evidence)), Some((512, vec!["header"])));
}

#[test]
fn any_bytes() {
    // `PPARSE_FUZZ_SECONDS` makes it go on for longer, with other data each time.
    let seconds = std::env::var("PPARSE_FUZZ_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    let began = std::time::Instant::now();
    let seed = if seconds > 0 { u64::from(std::process::id()) << 20 } else { 0x9e3779b97f4a7c15 };
    trial::damaged::<Tar>(&buried(&fixture(), 100), &[FRONT + 257, FRONT + 1024 + 257, FRONT + 2048 + 257], seed, |round| round < 20_000 || began.elapsed().as_secs() < seconds);
}
