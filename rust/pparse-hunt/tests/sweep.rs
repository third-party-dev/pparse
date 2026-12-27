//! The matcher gives what the shared cases say, and the same as a simple search on random data.

use pparse_cbor::Limits;
use pparse_hunt::{Bounds, Matcher, OwnTag, WORK, tags_of};
use pparse_msg::Identification;
use pparse_msg::hunt::{Pattern, Tag};

#[path = "common/json.rs"]
mod json;
use json::J;
#[path = "common/random.rs"]
mod random;
use random::{Random, compare, slice};

#[test]
fn shared_cases() {
    let (mut tried, mut shapes) = (0, 0);
    for case in &json::cases("sweeps") {
        let name = case.get("name").text();
        shapes += u32::from(name.starts_with("flatbuffer-"));
        let J::Map(entries) = case.get("entries") else { panic!() };
        let mut tags = vec![];
        for (entry, ident) in entries {
            let bytes = ident.hex();
            tags.extend(tags_of(&Identification::decode(&bytes, &Limits::DEFAULT).unwrap()).into_iter().map(|t| (entry.clone(), t)));
        }
        let only = case.get("tags");
        if *only != J::Null {
            tags.retain(|(e, t)| only.list().iter().any(|o| o.list()[0].text() == e && o.list()[1].text() == t.name));
        }
        let m = Matcher::new(tags);
        let data = case.get("data").hex();
        let (hits, next) = m.sweep(slice(&data), case.get("space").bounds(), case.get("range").bounds(), case.get("align").number(), case.get("max").number() as usize, WORK);
        let got: Vec<_> = hits.iter().map(|h| (m.tag(h.tag).0, m.tag(h.tag).1, h.offset, h.passed, h.unknown)).collect();
        let want: Vec<_> = case.get("hits").list().iter().map(|h| h.list()).map(|h| (h[0].text(), h[1].text(), h[2].number(), h[3].number(), h[4].number())).collect();
        assert_eq!(got, want, "{name}");
        assert_eq!(next, if let J::Number(n) = case.get("next") { Some(*n) } else { None }, "{name}");
        tried += 1;
    }
    assert!(tried >= 21, "{tried}");
    assert!(shapes >= 1);
    eprintln!("{tried} cases, {shapes} with shapes");
}

/// `PPARSE_FUZZ_SECONDS` makes it go on for longer, with other data each time.
#[test]
fn the_same_as_a_simple_search() {
    let seconds = std::env::var("PPARSE_FUZZ_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    let began = std::time::Instant::now();
    let mut r = Random(if seconds > 0 { u64::from(std::process::id()) << 20 | 1 } else { 0x9e3779b97f4a7c15 }, &[]);
    let (mut found, mut round) = (0, 0);
    while round < 400 || began.elapsed().as_secs() < seconds {
        let length = if round % 20 == 0 { 9000 } else { 1 + r.to(400) };
        let state = r.0;
        found += std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| compare(&mut r, length))).unwrap_or_else(|_| panic!("round {round}: length {length}, state {state}"));
        round += 1;
    }
    assert!(found > 4_000, "{found}");
    eprintln!("{round} rounds, {found} hits");
}

fn one(bytes: &[u8]) -> Matcher {
    let i = Identification { tags: Some(vec![Tag { name: "t", pattern: Pattern::Bytes { bytes, mask: None }, at: None, align: 1, checks: vec![] }]), ..Default::default() };
    Matcher::new(tags_of(&i).into_iter().map(|t| ("e".to_string(), t)).collect())
}

/// Patterns over the border of two blocks, and further away than a block.
#[test]
fn borders_of_blocks() {
    let mut data = vec![7u8; 3 << 18];
    let places = [0, (1 << 18) - 2, (1 << 18) + 1, (2 << 18) - 1, (2 << 18) + 3, (3 << 18) - 3];
    for p in places {
        data[p..p + 3].copy_from_slice(b"abc");
    }
    let all = Bounds { from: 0, to: data.len() as u64 };
    let (hits, next) = one(b"abc").sweep(slice(&data), all, all, 1, 65_536, WORK);
    assert_eq!((hits.iter().map(|h| h.offset as usize).collect::<Vec<_>>(), next), (places.to_vec(), None));
}

/// A hit at every place: the reply stays as small as asked, and the memory for it, too.
#[test]
fn many_hits() {
    let data = vec![1u8; 600_000];
    let all = Bounds { from: 0, to: data.len() as u64 };
    let (hits, next) = one(&[1, 1]).sweep(slice(&data), all, all, 1, 65_536, WORK);
    assert_eq!((hits.len(), next), (65_536, Some(65_536)));
    assert!(hits.capacity() < 1 << 18, "{}", hits.capacity());
}

/// The range goes further than the bytes: what is there is searched, and it ends.
#[test]
fn a_source_that_is_cut() {
    let data = b"..abc..ab";
    let all = Bounds { from: 0, to: 1 << 40 };
    let (hits, next) = one(b"abc").sweep(slice(data), all, all, 1, 65_536, WORK);
    assert_eq!((hits.len(), next), (1, None));
    let (hits, next) = one(b"abc").sweep(slice(data), all, Bounds { from: 9, to: 1 << 40 }, 1, 65_536, WORK);
    assert_eq!((hits.len(), next), (0, None));
    let far = Bounds { from: u64::MAX - 10, to: u64::MAX };
    assert_eq!(one(b"abc").sweep(|_, _| b"abcabcabc".to_vec(), far, far, 1, 9, u64::MAX).0.len(), 3);
}

/// Tags that a manifest can't have don't do harm.
#[test]
fn damaged_tags() {
    let t = |bytes: &[u8], mask: &[u8], align| ("e".to_string(), OwnTag { name: "t".into(), bytes: bytes.into(), mask: mask.into(), at: Some(u64::MAX), align, checks: vec![], shape: None, before: false });
    let m = Matcher::new(vec![t(b"", b"", 1), t(b"a", b"", 1), t(b"ab", b"\xff", 1), t(b"ab", b"", 0), t(&[1; 300], b"", 1)]);
    assert!(m.is_empty());
    let m = Matcher::new(vec![t(b"ab", b"", 1), t(b"ab", b"\0\0", u64::MAX)]);
    let all = Bounds { from: 0, to: 4 };
    assert!(m.sweep(slice(b"abab"), all, all, 1, 9, WORK).0.is_empty());
}
