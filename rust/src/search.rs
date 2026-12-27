//! Bytes in a layer. A layer can have 100 GB, and one session answers all views: so a search goes a part of the way with each request, and says
//! where to go on.

use memchr::memmem;

/// What is looked for.
pub struct Pattern {
    /// `None` stands for any byte.
    bytes: Vec<Option<u8>>,
    /// The longest part without such, and where in the pattern it is.
    part: Vec<u8>,
    before: usize,
    pub text: bool,
}

/// The longest pattern.
pub const MOST: usize = 1000;

impl Pattern {
    /// `"a text"` with or without quotes, or bytes: `50 4b ?? 04`, `0x504b0304`. Two hexadecimal digits alone are a text, as `ab` is a word.
    pub fn new(s: &str) -> Result<Pattern, String> {
        let t = s.trim();
        let quoted = t.len() > 2 && t.starts_with('"') && t.ends_with('"');
        let hex = if quoted { None } else { hex(t) };
        let (bytes, text): (Vec<Option<u8>>, bool) = match hex {
            Some(b) => (b, false),
            None if t.starts_with("0x") && !quoted => return Err("bytes have two digits each, as in 0x504b or 50 4b ?? 04".into()),
            // Spaces around a text can matter.
            None => ((if quoted { &t[1..t.len() - 1] } else { s }).bytes().map(Some).collect(), true),
        };
        if bytes.is_empty() || bytes.len() > MOST {
            return Err(format!("what is looked for has to have 1 to {MOST} bytes"));
        }
        let (mut best, mut from) = (0..0, 0);
        for i in 0..=bytes.len() {
            if bytes.get(i).copied().flatten().is_none() {
                if i - from > best.len() {
                    best = from..i;
                }
                from = i + 1;
            }
        }
        if best.is_empty() {
            return Err("one byte at least has to be known".into());
        }
        Ok(Pattern { part: bytes[best.clone()].iter().flatten().copied().collect(), before: best.start, bytes, text })
    }

    pub fn length(&self) -> usize {
        self.bytes.len()
    }

    /// What is looked for, as bytes.
    pub fn shown(&self) -> String {
        self.bytes.iter().map(|b| b.map_or("??".into(), |b| format!("{b:02x}"))).collect::<Vec<_>>().join(" ")
    }

    fn fits(&self, data: &[u8], at: usize) -> bool {
        data.get(at..at + self.bytes.len()).is_some_and(|d| d.iter().zip(&self.bytes).all(|(d, b)| b.is_none_or(|b| b == *d)))
    }

    /// The first match in `data` that `good` agrees with, or the last one.
    pub fn find(&self, data: &[u8], back: bool, good: impl Fn(usize) -> bool) -> Option<usize> {
        let ok = |at: &usize| self.fits(data, *at) && good(*at);
        if !back {
            let f = memmem::Finder::new(&self.part);
            let mut from = 0;
            while let Some(i) = f.find(&data[from..]) {
                if let Some(at) = (from + i).checked_sub(self.before).filter(ok) {
                    return Some(at);
                }
                from += i + 1;
            }
            return None;
        }
        let f = memmem::FinderRev::new(&self.part);
        let mut to = data.len();
        while let Some(i) = f.rfind(&data[..to]) {
            if let Some(at) = i.checked_sub(self.before).filter(ok) {
                return Some(at);
            }
            to = i + self.part.len() - 1;
        }
        None
    }
}

fn hex(t: &str) -> Option<Vec<Option<u8>>> {
    let known = t.strip_prefix("0x").or(t.strip_prefix("0X"));
    let words: Vec<&str> = known.unwrap_or(t).split_whitespace().collect();
    if known.is_none() && (words.len() < 2 || words.iter().any(|w| w.len() != 2)) {
        return None;
    }
    let all = words.concat();
    if all.len() % 2 != 0 || !all.is_ascii() {
        return None;
    }
    all.as_bytes().chunks(2).map(|two| match two {
        b"??" => Some(None),
        two if two.iter().all(u8::is_ascii_hexdigit) => u8::from_str_radix(std::str::from_utf8(two).ok()?, 16).ok().map(Some),
        _ => None,
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns() {
        let p = |s: &str| Pattern::new(s).map(|p| (p.shown(), p.text));
        assert_eq!(p("50 4b ?? 04"), Ok(("50 4b ?? 04".into(), false)));
        assert_eq!(p("0x504B"), Ok(("50 4b".into(), false)));
        assert_eq!(p("ab"), Ok(("61 62".into(), true)));
        assert_eq!(p("\"50 4b\""), Ok(("35 30 20 34 62".into(), true)));
        assert_eq!(p("be a"), Ok(("62 65 20 61".into(), true)));
        assert_eq!(p("ü"), Ok(("c3 bc".into(), true)));
        assert!(p("0x504").is_err() && p("0xzz").is_err() && p("").is_err() && p("?? ??").is_err() && p(&"a".repeat(1001)).is_err());

        let find = |s: &str, d: &[u8], back| Pattern::new(s).unwrap().find(d, back, |_| true);
        assert_eq!((find("aa", b"xaaax", false), find("aa", b"xaaax", true)), (Some(1), Some(2)));
        assert_eq!((find("61 ?? 62", b"a1ba2b", false), find("61 ?? 62", b"a1ba2b", true)), (Some(0), Some(3)));
        // The part that is known lies too near to an end.
        assert_eq!((find("?? 61", b"abxa", false), find("61 ??", b"abxa", true)), (Some(2), Some(0)));
        assert_eq!(Pattern::new("a").unwrap().find(b"aaa", false, |at| at > 1), Some(2));
    }
}
