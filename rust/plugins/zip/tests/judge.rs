//! The judge step: archives between foreign bytes, whole and cut at every byte.

use pparse_plugin_zip::Zip;
use pparse_sdk::cbor::{Limits, Value};
use pparse_sdk::msg::hunt::{Candidate, End, Verdict};
use pparse_sdk::trial;

const FRONT: usize = 1003;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/../../../fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/// Bytes that have no `PK`.
fn foreign(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 7 % 64) as u8).collect()
}

fn buried(zip: &[u8], behind: usize) -> Vec<u8> {
    [foreign(FRONT), zip.to_vec(), foreign(behind)].concat()
}

fn judge(data: &[u8], tag: &str, at: usize) -> Vec<u8> {
    trial::judge::<Zip>(data, (0, data.len() as u64), &Value::Null, tag, at as u64).unwrap()
}

fn candidate(said: &[u8]) -> Option<Candidate<'_>> {
    match Verdict::decode(said, &Limits::DEFAULT).unwrap() {
        Verdict::Candidate(c) => Some(c),
        _ => None,
    }
}

fn hits(data: &[u8], signature: &[u8]) -> Vec<usize> {
    (0..data.len()).filter(|i| data[*i..].starts_with(signature)).collect()
}

const LOCAL: &[u8] = b"PK\x03\x04";
const END: &[u8] = b"PK\x05\x06";

#[test]
fn from_the_end_to_the_start() {
    for (name, variant) in [("stored.zip", None), ("deflated.zip", None), ("descriptor.zip", None), ("methods.zip", None), ("zip64.zip", Some("zip64"))] {
        let zip = fixture(name);
        for behind in [0, 1, 500] {
            let data = buried(&zip, behind);
            let said = judge(&data, "end", *hits(&data, END).last().unwrap());
            let c = candidate(&said).unwrap();
            assert_eq!((c.start, c.length, c.end, c.checked, c.part), (FRONT as u64, zip.len() as u64, End::Exact, zip.len() as u64, false), "{name}");
            assert_eq!((c.evidence, c.variant), (vec!["end-record", "directory", "member"], variant.filter(|_| zip.windows(4).any(|w| w == b"PK\x06\x07"))), "{name}");
        }
    }
}

#[test]
fn a_comment_and_an_empty_archive() {
    let mut zip = fixture("stored.zip");
    let n = zip.len();
    zip[n - 2..].copy_from_slice(&5u16.to_le_bytes());
    zip.extend(b"hello");
    let data = buried(&zip, 9);
    let said = judge(&data, "end", FRONT + n - 22);
    assert_eq!(candidate(&said).map(|c| (c.start, c.length, c.end)), Some((FRONT as u64, zip.len() as u64, End::Claimed)));
    // The comment is cut: what is there is claimed.
    let data = &data[..FRONT + n + 2];
    let said = judge(data, "end", FRONT + n - 22);
    assert_eq!(candidate(&said).map(|c| (c.start, c.length, c.end, c.checked)), Some((FRONT as u64, n as u64 + 2, End::Claimed, n as u64)));

    let data = buried(&[END, &[0; 18]].concat(), 3);
    let said = judge(&data, "end", FRONT);
    assert_eq!(candidate(&said).map(|c| (c.start, c.length, c.end, c.evidence)), Some((FRONT as u64, 22, End::Exact, vec!["end-record", "empty"])));
}

/// Each member leads to the next, and the last to the directory.
#[test]
fn members_touch() {
    for name in ["stored.zip", "deflated.zip", "methods.zip", "zip64.zip"] {
        let data = buried(&fixture(name), 100);
        let mut at = FRONT;
        let mut count = 0;
        while data[at..].starts_with(LOCAL) {
            let said = judge(&data, "local", at);
            let c = candidate(&said).unwrap();
            assert_eq!((c.start, c.end, c.part, c.checked), (at as u64, End::Exact, true, c.length), "{name} {at}");
            at += c.length as usize;
            count += 1;
        }
        assert!(count > 0 && data[at..].starts_with(b"PK\x01\x02"), "{name} {at}");
    }
}

/// Sizes that come behind the data lead to the next header, too. Without them, the header alone can't say where the member ends.
#[test]
fn a_member_written_as_a_stream() {
    let zip = fixture("descriptor.zip");
    let next = hits(&zip, b"PK\x01\x02")[0].min(hits(&zip, LOCAL).get(1).copied().unwrap_or(usize::MAX));
    let said = judge(&buried(&zip, 100), "local", FRONT);
    let c = candidate(&said).unwrap();
    assert_eq!((c.start, c.length, c.end, c.checked, c.part), (FRONT as u64, next as u64, End::Exact, next as u64, true));
    assert_eq!(c.evidence, ["header", "size-later", "next"]);
    // A size that is wrong by one.
    let mut bad = zip.clone();
    bad[next - 8] ^= 1;
    let data = buried(&bad, 100);
    let said = judge(&data, "local", FRONT);
    let c = candidate(&said).unwrap();
    assert_eq!((c.start, c.length, c.end, c.part), (FRONT as u64, (data.len() - FRONT) as u64, End::Open, true));
    assert_eq!(c.evidence, ["header", "size-later"]);
}

/// Whatever is missing at the end or at the front, an exact end is the right one, and the start is never wrong.
#[test]
fn cut_at_every_byte() {
    for name in ["stored.zip", "deflated.zip", "descriptor.zip", "methods.zip", "zip64.zip"] {
        let zip = fixture(name);
        let whole = buried(&zip, 0);
        let mut ends = vec![(FRONT + zip.len()) as u64];
        ends.extend(hits(&whole, LOCAL).iter().chain(&hits(&whole, b"PK\x01\x02")).map(|n| *n as u64));
        for cut in FRONT..=whole.len() {
            for (data, from) in [(&whole[..cut], 0), (&whole[..], cut)] {
                for (tag, signature) in [("local", LOCAL), ("end", END)] {
                    for at in hits(data, signature).into_iter().filter(|at| *at >= from) {
                        let said = trial::judge::<Zip>(data, (from as u64, data.len() as u64), &Value::Null, tag, at as u64).unwrap_or_else(|e| panic!("{name} {cut} {tag} {at}: {e}"));
                        let Some(c) = candidate(&said) else {
                            assert_eq!(Verdict::decode(&said, &Limits::DEFAULT).map(|v| v != Verdict::No), Ok(true), "{name} {cut} {tag} {at}: a cut archive is not `no`");
                            continue;
                        };
                        if c.end == End::Exact {
                            assert!(ends.contains(&(c.start + c.length)), "{name} {cut} {tag} {at} {c:?}");
                        }
                        if !c.part {
                            assert_eq!(c.start, FRONT as u64, "{name} {cut} {tag} {at}");
                        }
                    }
                }
            }
        }
    }
}

/// Fields that lie: no panic, no read outside, and never an archive with a start that is not there.
#[test]
fn damaged_fields() {
    let zip = fixture("zip64.zip");
    let clean = buried(&zip, 40);
    for (tag, signature) in [("local", LOCAL), ("end", END)] {
        let at = *hits(&clean, signature).last().unwrap();
        for i in at.saturating_sub(80)..(at + 40).min(clean.len()) {
            for value in [0, 1, 0x7f, 0xff] {
                let mut data = clean.clone();
                data[i] = value;
                if data[at..].starts_with(signature) {
                    judge(&data, tag, at);
                }
                let last = data.len().min(i + 8);
                data[i..last].fill(value);
                if data[at..].starts_with(signature) {
                    judge(&data, tag, at);
                }
            }
        }
    }
}

#[test]
fn chance_is_no() {
    let mut data = foreign(3000);
    data[1000..1004].copy_from_slice(END);
    assert_eq!(judge(&data, "end", 1000), [0x81, 0x62, b'n', b'o']);
    data[1000..1004].copy_from_slice(LOCAL);
    data[1026..1028].fill(0);
    assert_eq!(judge(&data, "local", 1000), [0x81, 0x62, b'n', b'o']);
}

#[test]
fn any_bytes() {
    let fixtures = ["stored.zip", "descriptor.zip", "methods.zip", "zip64.zip"].map(fixture).concat();
    let data = buried(&fixtures, 100);
    let places = [hits(&data, LOCAL), hits(&data, END)].concat();
    // `PPARSE_FUZZ_SECONDS` makes it go on for longer, with other data each time.
    let seconds = std::env::var("PPARSE_FUZZ_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    let began = std::time::Instant::now();
    let seed = if seconds > 0 { u64::from(std::process::id()) << 20 } else { 0x9e3779b97f4a7c15 };
    trial::damaged::<Zip>(&data, &places, seed, |round| round < 20_000 || began.elapsed().as_secs() < seconds);
}
