//! What the recipe of a format says about bytes (spec/hunting.md, "Frames"). The twin of Python's `frames.py`.

use pparse_core::digest::{Adler32, Crc32, Crc32c};
use pparse_msg::frame::{Chunks, Frame, Kind, Length, Num, Op, Place, Size, Table, Which};

const ENTRIES: u64 = 4096;
/// Bytes that are looked through at a time, and what a read of a few numbers gets.
const BLOCK: u64 = 1 << 20;
const NEAR: u64 = 4096;
/// How much is looked through for the last of a mark.
const MARKS: u64 = 64 << 20;

/// What all frames of a file can take.
pub struct Budget {
    steps: u64,
    bytes: u64,
}

impl Default for Budget {
    fn default() -> Self {
        Budget { steps: 1 << 20, bytes: 256 << 20 }
    }
}

pub struct Framed {
    /// `None`: the end was not found.
    pub length: Option<u64>,
    pub end: &'static str,
    pub confidence: &'static str,
    pub evidence: Vec<&'static str>,
}

enum Stop {
    /// This is no frame.
    No,
    Cut,
}

/// The bytes from the start of the format on.
struct Look<'a, G> {
    get: G,
    room: u64,
    budget: &'a mut Budget,
    at: u64,
    near: Vec<u8>,
}

fn up(a: u128, b: u64) -> u128 {
    a.div_ceil(b.into()) * u128::from(b)
}

fn small(n: u128) -> Option<u64> {
    n.try_into().ok()
}

impl<G: FnMut(u64, u64) -> Vec<u8>> Look<'_, G> {
    /// `n` bytes, NEAR at most, if they are there.
    fn few(&mut self, at: u64, n: u64) -> Option<&[u8]> {
        let end = at.checked_add(n).filter(|e| *e <= self.room)?;
        if at < self.at || end > self.at + self.near.len() as u64 {
            (self.at, self.near) = (at, (self.get)(at, NEAR.min(self.room - at)));
        }
        let from = (at - self.at) as usize;
        self.near.get(from..from + n as usize)
    }

    fn field(&mut self, from: u64, p: Place) -> Option<u64> {
        self.few(from.checked_add(p.at)?, p.form.width()).map(|b| p.form.value(b))
    }

    fn has(&mut self, from: u64, at: u64, want: &[u8]) -> Option<bool> {
        self.few(from.checked_add(at)?, want.len() as u64).map(|b| b == want)
    }

    fn num(&mut self, n: &Num) -> Option<u64> {
        match n {
            Num::Is(n) => Some(*n),
            Num::Field(p) => self.field(0, *p),
            Num::Swap(n, a, b) => self.num(n).map(|n| if n == *a { *b } else { n }),
            Num::Two(op, a, b) => {
                let (a, b) = (self.num(a)?, self.num(b)?);
                let wide = u128::from(a);
                match op {
                    Op::Add => a.checked_add(b),
                    Op::Sub => a.checked_sub(b),
                    Op::Mul => a.checked_mul(b),
                    Op::Shl if b < 64 => small(wide << b),
                    Op::Align if b > 0 => small(up(wide, b)),
                    _ => None,
                }
            }
        }
    }

    fn must(&mut self, n: &Num) -> Result<u64, Stop> {
        self.num(n).ok_or(Stop::No)
    }

    fn step(&mut self) -> Result<(), Stop> {
        self.budget.steps = self.budget.steps.checked_sub(1).ok_or(Stop::No)?;
        Ok(())
    }

    fn find(&mut self, mark: &[u8], start: u64, last: bool) -> Result<u64, Stop> {
        if last && self.room - start > MARKS {
            return Err(Stop::No);
        }
        let (mut at, mut found) = (start, None);
        while at < self.room {
            let n = BLOCK.min(self.room - at);
            self.budget.bytes = self.budget.bytes.checked_sub(n).ok_or(Stop::No)?;
            let data = (self.get)(at, (n + mark.len() as u64 - 1).min(self.room - at));
            let mut places = data.windows(mark.len());
            if let Some(i) = if last { places.rposition(|w| w == mark) } else { places.position(|w| w == mark) } {
                found = Some(at + i as u64);
                if !last {
                    break;
                }
            }
            at += n;
        }
        found.ok_or(Stop::Cut)
    }

    /// `None` if the limit is reached.
    fn sum(&mut self, kind: Kind, start: u64, to: u64, zero: Option<(u64, u64)>) -> Option<u64> {
        self.budget.bytes = self.budget.bytes.checked_sub(to - start)?;
        let (mut crc, mut crcc, mut adler) = (Crc32::new(), Crc32c::new(), Adler32::new());
        let mut at = start;
        while at < to {
            let n = BLOCK.min(to - at);
            let mut data = (self.get)(at, n);
            if let Some((from, length)) = zero {
                let end = at + data.len() as u64;
                let (low, high) = (from.max(at), from.saturating_add(length).min(end));
                if low < high {
                    data[(low - at) as usize..(high - at) as usize].fill(0);
                }
            }
            match kind {
                Kind::Crc32 => crc.update(&data),
                Kind::Crc32c => crcc.update(&data),
                Kind::Adler32 => adler.update(&data),
            }
            at += n;
        }
        Some(match kind {
            Kind::Crc32 => crc.value(),
            Kind::Crc32c => crcc.value(),
            Kind::Adler32 => adler.value(),
        }
        .into())
    }

    /// The length that a chunk says.
    fn said(&mut self, at: u64, c: &Chunks) -> Option<u64> {
        let length = match c.length {
            Length::At(p) => self.field(at, p)?,
            Length::Bytes(count, first) => {
                let many = self.few(at.checked_add(count)?, 1)?[0];
                u64::from(many) + self.few(at.checked_add(first)?, many.into())?.iter().map(|b| u64::from(*b)).sum::<u64>()
            }
        };
        match c.long {
            Some((value, p)) if value == length => self.field(at, p),
            _ => Some(length),
        }
    }

    /// The end of chunks, and what it is. `tested` gets for each sum if it was right.
    fn walk(&mut self, c: &Chunks, tested: &mut Vec<Option<bool>>) -> Result<(u64, &'static str), Stop> {
        let (mut at, mut n) = (c.at, 0);
        let count = c.count.as_ref().map(|n| self.must(n)).transpose()?;
        let within = c.within.as_ref().map(|(least, most)| Ok::<_, Stop>(*least..=self.must(most)?)).transpose()?;
        let ends = c.last.is_some() || count.is_some();
        loop {
            if count == Some(n) {
                return Ok((at, "exact"));
            }
            if !ends && at == self.room && n > 0 {
                return Ok((at, "claimed"));
            }
            self.step()?;
            if let Some((place, only)) = &c.only {
                let got: Vec<_> = only.iter().map(|b| self.has(at, *place, b)).collect();
                if !got.contains(&Some(true)) {
                    return match (ends, n) {
                        (true, _) if got.contains(&None) => Err(Stop::Cut),
                        (true, _) | (_, 0) => Err(Stop::No),
                        _ => Ok((at, "claimed")),
                    };
                }
            }
            let length = self.said(at, c).ok_or(Stop::Cut)?;
            if within.as_ref().is_some_and(|w| !w.contains(&length)) {
                return if ends || n == 0 { Err(Stop::No) } else { Ok((at, "claimed")) };
            }
            let size = up(u128::from(c.add) + u128::from(length), c.align);
            if size == 0 {
                return Err(Stop::No);
            }
            let mut last = false;
            if let Some((place, b)) = &c.last {
                last = self.has(at, *place, b).ok_or(Stop::Cut)?;
            }
            if let (true, Some(mark)) = (last, &c.mark) {
                return Ok((self.find(mark, at, false)? + mark.len() as u64, "exact"));
            }
            let end = small(u128::from(at) + size).filter(|e| *e <= self.room).ok_or(Stop::Cut)?;
            if let Some((kind, start, form)) = c.sum {
                let to = (end - at).checked_sub(form.width()).filter(|to| *to >= start);
                tested.push(match to {
                    None => Some(false),
                    Some(to) => {
                        let v = self.sum(kind, at + start, at + to, None);
                        v.map(|v| Some(v) == self.field(at, Place { at: to, form }))
                    }
                });
            }
            (at, n) = (end, n + 1);
            if last {
                return Ok((at, "exact"));
            }
        }
    }

    fn table(&mut self, t: &Table) -> Result<u128, Stop> {
        let (at, count) = (self.must(&t.at)?, self.must(&t.count)?);
        if count > ENTRIES {
            return Err(Stop::No);
        }
        let mut end = u128::from(at) + u128::from(count) * u128::from(t.each);
        if end > self.room.into() {
            return Err(Stop::Cut);
        }
        for n in 0..count {
            self.step()?;
            let from = at + n * t.each;
            let (offset, length) = (self.field(from, t.offset), self.field(from, t.length));
            let (Some(offset), Some(length)) = (offset, length) else { return Err(Stop::Cut) };
            end = end.max(u128::from(offset) + u128::from(length) + u128::from(t.add));
        }
        Ok(up(end, t.align))
    }

    /// The size that a frame has for these bytes.
    fn size<'f>(&mut self, f: &'f Frame) -> Option<&'f Size> {
        match &f.size {
            Size::Cases(all) => all.iter().find(|(at, want, _)| self.has(0, *at, want) == Some(true)).map(|c| &c.2),
            one => Some(one),
        }
    }

    fn end(&mut self, size: &Size, tested: &mut Vec<Option<bool>>) -> Result<(u64, &'static str), Stop> {
        let end = match size {
            Size::Number(n) => self.must(n)?.into(),
            Size::Chunks(c) => {
                let (end, ends) = self.walk(c, tested)?;
                return if end > self.room { Err(Stop::Cut) } else { Ok((end, ends)) };
            }
            Size::Table(t) => self.table(t)?,
            Size::Mark(mark, extra, which) => u128::from(self.find(mark, 0, *which == Which::Last)?) + mark.len() as u128 + u128::from(*extra),
            Size::Cases(_) => return Err(Stop::No),
        };
        small(end).filter(|e| *e <= self.room).map(|e| (e, "claimed")).ok_or(Stop::Cut)
    }
}

/// From the first 64 bytes to the end, without a gap.
fn covered(ranges: &mut [(u64, u64)], end: u64) -> bool {
    ranges.sort_unstable();
    ranges.iter().fold(64, |to: u64, (start, stop)| if *start <= to { to.max(*stop) } else { to }) >= end
}

/// What a frame says about the bytes that `get` (from, how many) gives, of which there are `room`. `None`: it is no frame.
pub fn look(f: &Frame, get: impl FnMut(u64, u64) -> Vec<u8>, room: u64, budget: &mut Budget) -> Option<Framed> {
    let mut b = Look { get, room, budget, at: 0, near: Vec::new() };
    let mut tested = Vec::new();
    let size = b.size(f)?;
    let (end, ends) = match b.end(size, &mut tested) {
        Ok(e) => e,
        Err(Stop::No) => return None,
        Err(Stop::Cut) => {
            let wrong = tested.contains(&Some(false));
            let mut evidence = vec!["cut"];
            if wrong {
                evidence.push("sum-wrong");
            }
            let good = tested.contains(&Some(true)) && !wrong;
            return Some(Framed { length: None, end: "open", confidence: if good { "likely" } else { "weak" }, evidence });
        }
    };
    if end == 0 {
        return None;
    }
    let all_chunks = !tested.is_empty() && tested.iter().all(|t| *t == Some(true));
    let mut ranges = Vec::new();
    for s in &f.sums {
        let (start, length, value) = (b.num(&s.from), b.num(&s.length), b.field(0, s.at));
        let to = start.zip(length).and_then(|(s, l)| s.checked_add(l)).filter(|to| *to <= room);
        let (Some(start), Some(to), Some(value)) = (start, to, value) else {
            tested.push(Some(false));
            continue;
        };
        tested.push(b.sum(s.kind, start, to, s.zero).map(|v| v == value));
        ranges.push((start, to));
    }
    let (word, plain) = match size {
        Size::Number(_) => ("size", "likely"),
        Size::Chunks(_) => ("chunks", "likely"),
        Size::Table(_) => ("table", "likely"),
        Size::Mark(..) | Size::Cases(_) => ("mark", "weak"),
    };
    let (confidence, sum) = if tested.contains(&Some(false)) {
        ("weak", Some("sum-wrong"))
    } else if tested.contains(&None) {
        (plain, Some("sum-not-tested"))
    } else if tested.is_empty() {
        (plain, None)
    } else if all_chunks || covered(&mut ranges, end) {
        ("sure", Some("sum"))
    } else {
        ("likely", Some("sum-of-header"))
    };
    let mut evidence = vec![word];
    evidence.extend(sum);
    Some(Framed { length: Some(end), end: ends, confidence, evidence })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pparse_core::digest::Sha256;

    /// python/tests/test_hunt_frames.py has the same numbers.
    const DAMAGED: &str = "378ce86263530e00c46897d9528bf0cb556692d0871ab1524433dfe08590e7dc";
    const DAMAGED_DATA: &str = "624f446d7cb7b792f571b1e51096751e0c8007296991c610d3a154de0ffc118d";

    /// (name, the frame, the bytes, what it says). `frames.json` has one member per line.
    fn cases() -> Vec<(String, Vec<u8>, Vec<u8>, String)> {
        let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../spec/vectors/frames.json")).unwrap();
        let hex = |v: &str| -> Vec<u8> { (0..v.len()).step_by(2).map(|n| u8::from_str_radix(&v[n..n + 2], 16).unwrap()).collect() };
        let mut out: Vec<(String, Vec<u8>, Vec<u8>, String)> = Vec::new();
        for line in text.lines() {
            let line = line.trim().trim_end_matches(',');
            let (key, value) = line.split_once(": ").unwrap_or(("", line));
            let word = value.trim_matches('"');
            match (key, out.last_mut()) {
                ("\"name\"", _) => out.push((word.into(), Vec::new(), Vec::new(), String::new())),
                ("\"frame\"", Some(c)) => c.1 = hex(word),
                ("\"data\"", Some(c)) => c.2 = hex(word),
                ("\"says\"", Some(c)) if word == "null" => c.3 = "none\n".into(),
                ("\"length\"", Some(c)) => c.3 = if word == "null" { "None ".into() } else { format!("{word} ") },
                ("\"end\"" | "\"confidence\"", Some(c)) => c.3 += &format!("{word} "),
                // Of the evidence.
                ("", Some(c)) if value.starts_with('"') => c.3 += &format!("{word},"),
                ("", Some(c)) if value == "]" && c.3.ends_with(',') => {
                    c.3.pop();
                    c.3.push('\n');
                }
                _ => {}
            }
        }
        out
    }

    fn says(f: &Frame, data: &[u8]) -> String {
        let get = |at: u64, n: u64| data[at as usize..((at + n) as usize).min(data.len())].to_vec();
        match look(f, get, data.len() as u64, &mut Budget::default()) {
            None => "none\n".into(),
            Some(f) => format!("{} {} {} {}\n", f.length.map_or("None".into(), |n| n.to_string()), f.end, f.confidence, f.evidence.join(",")),
        }
    }

    /// Each prefix, and each with one byte that is another.
    fn changed(data: &[u8], mut f: impl FnMut(&[u8])) {
        for n in 0..data.len() {
            f(&data[..n]);
            for change in [1, 0x20, 0xff] {
                let mut bad = data.to_vec();
                bad[n] ^= change;
                f(&bad);
            }
        }
    }

    #[test]
    fn the_shared_cases() {
        let cases = cases();
        assert!(cases.len() >= 75, "{}", cases.len());
        for (name, frame, data, want) in cases {
            assert_eq!(says(&Frame::decode(&frame).unwrap(), &data), want, "{name}");
        }
    }

    #[test]
    fn damaged() {
        let (mut out, mut data_out) = (Sha256::new(), Sha256::new());
        for (_, frame, data, _) in cases() {
            changed(&frame, |bad| out.update(Frame::decode(bad).map_or("bad\n".into(), |f| says(&f, &data)).as_bytes()));
            let good = Frame::decode(&frame).unwrap();
            changed(&data, |bad| data_out.update(says(&good, bad).as_bytes()));
        }
        let hex = |s: Sha256| s.finalize().iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!((hex(out).as_str(), hex(data_out).as_str()), (DAMAGED, DAMAGED_DATA));
    }
}
