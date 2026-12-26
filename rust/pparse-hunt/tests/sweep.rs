//! The matcher gives what the shared cases say, and the same as a simple search on random data.

use pparse_cbor::Limits;
use pparse_hunt::{Bounds, Hit, Matcher, OwnTag, WORK, tags_of};
use pparse_msg::Identification;
use pparse_msg::hunt::{Check, Need, Number, Pattern, Tag, Test};

/// Just enough JSON for hunt.json.
#[derive(Debug, Clone, PartialEq)]
enum J {
    Null,
    Number(u64),
    Text(String),
    List(Vec<J>),
    Map(Vec<(String, J)>),
}

impl J {
    fn parse(s: &mut &[u8]) -> J {
        let skip = |s: &mut &[u8]| *s = s.trim_ascii_start();
        skip(s);
        let c = s[0];
        match c {
            b'{' | b'[' => {
                let (mut list, mut map) = (vec![], vec![]);
                *s = &s[1..];
                loop {
                    skip(s);
                    match s[0] {
                        b'}' => {
                            *s = &s[1..];
                            return J::Map(map);
                        }
                        b']' => {
                            *s = &s[1..];
                            return J::List(list);
                        }
                        b',' => *s = &s[1..],
                        _ if c == b'[' => list.push(J::parse(s)),
                        _ => {
                            let J::Text(key) = J::parse(s) else { panic!() };
                            skip(s);
                            *s = &s[1..];
                            map.push((key, J::parse(s)));
                        }
                    }
                }
            }
            b'"' => {
                let mut out = vec![];
                *s = &s[1..];
                while s[0] != b'"' {
                    *s = &s[usize::from(s[0] == b'\\')..];
                    out.push(s[0]);
                    *s = &s[1..];
                }
                *s = &s[1..];
                J::Text(String::from_utf8(out).unwrap())
            }
            _ => {
                let n = s.iter().position(|c| !c.is_ascii_alphanumeric()).unwrap();
                let word = std::str::from_utf8(&s[..n]).unwrap();
                *s = &s[n..];
                word.parse().map_or(J::Null, J::Number)
            }
        }
    }

    fn get(&self, key: &str) -> &J {
        let J::Map(m) = self else { panic!() };
        &m.iter().find(|(k, _)| k == key).unwrap().1
    }

    fn list(&self) -> &[J] {
        if let J::List(l) = self { l } else { &[] }
    }

    fn number(&self) -> u64 {
        if let J::Number(n) = self { *n } else { panic!("{self:?}") }
    }

    fn text(&self) -> &str {
        if let J::Text(t) = self { t } else { panic!("{self:?}") }
    }

    fn hex(&self) -> Vec<u8> {
        let t = self.text();
        (0..t.len()).step_by(2).map(|n| u8::from_str_radix(&t[n..n + 2], 16).unwrap()).collect()
    }

    fn bounds(&self) -> Bounds {
        Bounds { from: self.list()[0].number(), to: self.list()[1].number() }
    }
}

fn slice(data: &[u8]) -> impl FnMut(u64, u64) -> Vec<u8> {
    move |at, n| data[(at as usize).min(data.len())..((at + n) as usize).min(data.len())].to_vec()
}

#[test]
fn shared_cases() {
    let text = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../spec/vectors/hunt.json")).unwrap();
    let all = J::parse(&mut text.as_slice());
    let (mut tried, mut shapes) = (0, 0);
    for case in all.get("sweeps").list() {
        let name = case.get("name").text();
        // The shape is a task of its own (yannt-cimj.48).
        if name.starts_with("flatbuffer-") {
            shapes += 1;
            continue;
        }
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
    eprintln!("{tried} cases, {shapes} with shapes left out");
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn to(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.to(of.len() as u64) as usize]
    }

    /// Few different bytes, so that patterns are there.
    fn bytes(&mut self, n: u64) -> Vec<u8> {
        (0..n).map(|_| self.pick(&[0, 1, 2, 255])).collect()
    }

    fn number(&mut self) -> Number {
        self.pick(&[Number::U8, Number::U16Le, Number::U16Be, Number::U32Le, Number::U32Be, Number::U64Le, Number::U64Be])
    }

    fn tag(&mut self, n: usize) -> OwnTag {
        let long = 2 + self.to(4);
        let bytes = self.bytes(long);
        let mut mask = vec![];
        if self.to(3) == 0 {
            mask = (0..long).map(|_| self.pick(&[0, 1, 255, 255])).collect();
            if mask.iter().filter(|m| **m == 255).count() < 2 {
                (mask[0], mask[long as usize - 1]) = (255, 255);
            }
        }
        let checks = (0..self.to(4)).map(|_| {
            let near = self.pick(&[3, 12, 4096]);
            let mut off = || self.to(2 * near + 1) as i64 - near as i64;
            let (at, other) = (off(), off());
            let test = match self.to(6) {
                0 => Test::Range(self.to(3), 1 << self.to(64)),
                1 => Test::In(vec![0, 1, 258, 513]),
                2 => Test::Mask { mask: 1, value: self.to(2) },
                3 => Test::Multiple(1 + self.to(4)),
                4 => Test::Same { at: other, number: self.number() },
                _ => Test::Fits(self.pick(&[0, 10, u64::MAX])),
            };
            Check { need: if matches!(test, Test::Fits(_)) || self.to(2) == 0 { Need::Supporting } else { Need::Required }, at, number: self.number(), test }
        });
        let checks = checks.collect();
        let at = if self.to(3) == 0 { None } else { Some(self.to(20)) };
        OwnTag { name: format!("t{n}"), bytes, mask, at, align: if at.is_some() { 1 + self.to(4) } else { 1 }, checks }
    }
}

/// As the specification says it, one offset and one tag after the other.
fn simple(tags: &[(String, OwnTag)], data: &[u8], space: Bounds, range: Bounds, align: u64) -> Vec<(u64, usize, u64, u64)> {
    let number = |at: i64, n: Number| -> Option<u64> {
        let width = match n {
            Number::U8 => 1,
            Number::U16Le | Number::U16Be => 2,
            Number::U32Le | Number::U32Be => 4,
            _ => 8,
        };
        if at < space.from as i64 || at + width > space.to as i64 {
            return None;
        }
        let mut b = data[at as usize..(at + width) as usize].to_vec();
        if matches!(n, Number::U8 | Number::U16Be | Number::U32Be | Number::U64Be) {
            b.reverse();
        }
        b.resize(8, 0);
        Some(u64::from_le_bytes(b.try_into().unwrap()))
    };
    let mut out = vec![];
    for at in range.from..range.to {
        'tags: for (n, (_, t)) in tags.iter().enumerate() {
            let place = at as i64;
            if let Some(before) = t.at {
                let start = place - before as i64 - space.from as i64;
                if start < 0 || start % align as i64 != 0 || start % t.align as i64 != 0 {
                    continue;
                }
            }
            if at + t.bytes.len() as u64 > space.to || (0..t.bytes.len()).any(|k| (data[at as usize + k] ^ t.bytes[k]) & t.mask.get(k).unwrap_or(&255) != 0) {
                continue;
            }
            let (mut passed, mut unknown) = (0, 0);
            for (k, c) in t.checks.iter().enumerate() {
                let result = number(place + c.at, c.number).and_then(|v| {
                    Some(match &c.test {
                        Test::Range(a, b) => *a <= v && v <= *b,
                        Test::In(l) => l.contains(&v),
                        Test::Mask { mask, value } => v & mask == *value,
                        Test::Multiple(m) => v % m == 0,
                        Test::Same { at, number: n } => number(place + at, *n)? == v,
                        Test::Fits(m) => (place + c.at) as i128 + v as i128 + *m as i128 <= space.to as i128,
                    })
                });
                match result {
                    Some(true) => passed |= 1 << k,
                    Some(false) if c.need == Need::Required => continue 'tags,
                    Some(false) => {}
                    None => unknown |= 1 << k,
                }
            }
            out.push((at, n, passed, unknown));
        }
    }
    out
}

#[test]
fn the_same_as_a_simple_search() {
    let mut r = Random(0x9e3779b97f4a7c15);
    let mut found = 0;
    for round in 0..400 {
        let length = if round % 20 == 0 { 9000 } else { 1 + r.to(400) };
        let data = r.bytes(length);
        let space = Bounds { from: r.to(length.min(30)), to: length - r.to(length.min(30)) };
        let space = if space.from < space.to { space } else { Bounds { from: 0, to: length } };
        let from = space.from + r.to(space.to - space.from);
        let range = Bounds { from, to: from + r.to(space.to - from + 1) };
        let tags: Vec<_> = (0..1 + r.to(12) as usize).map(|n| (r.pick(&["a", "b", "c"]).to_string(), r.tag(n))).collect();
        let m = Matcher::new(tags.clone());
        let mut sorted = tags;
        sorted.sort_by(|a, b| (&a.0, &a.1.name).cmp(&(&b.0, &b.1.name)));
        let align = r.pick(&[1, 1, 2, 7]);
        let want = simple(&sorted, &data, space, range, align);
        found += want.len();
        for (max, work) in [(65_536, WORK), (1, WORK), (5, 13), (65_536, 1), (65_536, 100)] {
            // In parts, as a hunt asks for them.
            let (mut got, mut pos, mut rounds): (Vec<Hit>, _, _) = (vec![], Some(range.from), 0);
            while let Some(from) = pos.filter(|p| *p < range.to) {
                let (hits, next) = m.sweep(slice(&data), space, Bounds { from, to: range.to }, align, max, work);
                assert!(next.is_none_or(|n| n > from && n < range.to), "{next:?}");
                assert!(hits.iter().filter(|h| Some(h.offset) != hits.last().map(|l| l.offset)).count() < max);
                got.extend(hits);
                (pos, rounds) = (next, rounds + 1);
            }
            let got: Vec<_> = got.iter().map(|h| (h.offset, h.tag as usize, h.passed, h.unknown)).collect();
            assert_eq!(got, want, "round {round}, max {max}, work {work}, {rounds} requests");
        }
    }
    assert!(found > 4_000, "{found}");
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
    let t = |bytes: &[u8], mask: &[u8], align| ("e".to_string(), OwnTag { name: "t".into(), bytes: bytes.into(), mask: mask.into(), at: Some(u64::MAX), align, checks: vec![] });
    let m = Matcher::new(vec![t(b"", b"", 1), t(b"a", b"", 1), t(b"ab", b"\xff", 1), t(b"ab", b"", 0), t(&[1; 300], b"", 1)]);
    assert!(m.is_empty());
    let m = Matcher::new(vec![t(b"ab", b"", 1), t(b"ab", b"\0\0", u64::MAX)]);
    let all = Bounds { from: 0, to: 4 };
    assert!(m.sweep(slice(b"abab"), all, all, 1, 9, WORK).0.is_empty());
}
