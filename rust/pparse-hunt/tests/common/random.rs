//! The matcher against a simple search: for its tests and for the fuzz target `hunt_matcher`.

use pparse_hunt::{Bounds, Hit, Matcher, OwnTag, WORK};
use pparse_msg::hunt::{Check, Need, Number, Test};

pub fn slice(data: &[u8]) -> impl FnMut(u64, u64) -> Vec<u8> {
    move |at, n| data[(at as usize).min(data.len())..((at + n) as usize).min(data.len())].to_vec()
}

/// Numbers from given bytes, as a fuzzer has them, and then from the state.
pub struct Random<'a>(pub u64, pub &'a [u8]);

impl Random<'_> {
    pub fn next(&mut self) -> u64 {
        if let Some((n, rest)) = self.1.split_first_chunk() {
            self.1 = rest;
            self.0 ^= u64::from(u16::from_le_bytes(*n)) << 32;
            return u16::from_le_bytes(*n).into();
        }
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn to(&mut self, n: u64) -> u64 {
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
        OwnTag { name: format!("t{n}"), bytes, mask, at, align: if at.is_some() { 1 + self.to(4) } else { 1 }, checks, shape: None, before: false }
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

/// Some tags in some bytes: the matcher gives the same hits, however they are asked for. Returns how many there were.
pub fn compare(r: &mut Random, length: u64) -> usize {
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
        assert_eq!(got, want, "max {max}, work {work}, {rounds} requests");
    }
    want.len()
}
