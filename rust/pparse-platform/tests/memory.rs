//! Memory whose source answers with damaged messages: whatever it says, the host ends, and takes no more memory than there is. `PPARSE_FUZZ_SECONDS` lets it go on
//! for longer, with other data each time.

use pparse_msg::source::*;
use pparse_platform::memory::{Memory, Piece, addresses};
use pparse_platform::source::{Fault, Source, Stop};
use std::time::{Duration, Instant};

fn next(seed: &mut u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed
}

/// A good source, and one answer in `every` is damaged as if it came from a pipe.
struct Garbled {
    seed: u64,
    every: u64,
    speed: Speed,
}

const START: u64 = 0xffff_0000;
const LENGTH: u64 = 40_000;

impl Garbled {
    fn good(&self, ask: &Ask, buf: &mut [u8]) -> Say {
        match ask {
            Ask::Hello => Say::Hello(Hello { name: "g".into(), release: "1".into(), capabilities: vec![Capability::Read, Capability::Map], schemes: vec!["g".into()], at_exit: AtExit::Resumed }),
            Ask::Open { .. } => Say::Open { handle: 1, kind: Kind::Bytes },
            Ask::About { .. } => Say::About(About { length: None, stability: Stability::Still, snapshot: Some(vec![1]), block: 4096, align: 4, speed: self.speed }),
            Ask::Map { .. } => {
                let one = |n: u64, state| Mapped { start: START + n * LENGTH, length: LENGTH, state, label: Some(Label::Text("l".into())) };
                Say::Map { ranges: vec![one(0, State::Readable), one(1, State::Readable), one(2, State::Unsafe), one(4, State::Readable)], next: None }
            }
            Ask::Read { offset, .. } => {
                buf.iter_mut().enumerate().for_each(|(n, b)| *b = (offset + n as u64) as u8);
                Say::Read { got: buf.len() as u64, reason: Reason::Complete, message: None }
            }
            _ => Say::Close,
        }
    }
}

impl Source for Garbled {
    fn answer(&mut self, ask: &Ask, buf: &mut [u8], _: &Stop) -> Result<Say, Fault> {
        let say = self.good(ask, buf);
        if next(&mut self.seed) % self.every > 0 {
            return Ok(say);
        }
        let mut bytes = say.encode(1, buf);
        // The bytes that were read are at the end, and as good as any.
        let near = bytes.len().min(120) as u64;
        for _ in 0..1 + next(&mut self.seed) % 3 {
            let at = (next(&mut self.seed) % near) as usize;
            bytes[at] = if next(&mut self.seed) % 2 == 0 { bytes[at] ^ 1 << (next(&mut self.seed) % 8) } else { next(&mut self.seed) as u8 };
        }
        match Say::decode(&bytes) {
            Ok((_, say, read)) => {
                let n = read.len().min(buf.len());
                buf[..n].copy_from_slice(&read[..n]);
                Ok(say)
            }
            Err(_) => Err(Fault::NoMessage),
        }
    }
}

#[test]
fn damaged_answers() {
    let seconds = std::env::var("PPARSE_FUZZ_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    let mut seed = if seconds > 0 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u64 | 1 } else { 0xfeed_beef_cafe_f001 };
    println!("seed {seed}");
    let until = Instant::now() + Duration::from_secs(seconds);
    let (mut round, mut opened, mut slowest) = (0, 0, Duration::ZERO);
    while round < 3000 || Instant::now() < until {
        round += 1;
        let begun = Instant::now();
        let speed = [Speed::Fast, Speed::Network, Speed::Slow][round % 3];
        let source = Garbled { seed: next(&mut seed), every: 1 + next(&mut seed) % 12, speed };
        let Ok(m) = Memory::open(Box::new(source), "g:x", Vec::new(), None) else { continue };
        opened += 1;
        for p in m.pieces(&[], &[(0, u64::MAX)]) {
            let Piece::Region { region: r, allowed } = p else { continue };
            assert!(r.from < r.to && !r.parts.is_empty());
            // A length that a damaged number says can be anything, and a time ends it.
            let limit = Instant::now() + Duration::from_millis(50);
            let to = r.to.min(r.from.saturating_add(1 << 20));
            if let Ok((copied, holes)) = m.copy(r.from, to, allowed, Some(limit)) {
                let mut all: Vec<_> = copied.iter().map(|c| (c.from, c.to)).chain(holes.iter().map(|h| (h.from, h.to))).collect();
                all.sort_unstable();
                // Each address is there once: as a copy or as a hole.
                assert_eq!((all[0].0, all[all.len() - 1].1), (r.from, to));
                assert!(all.windows(2).all(|w| w[0].1 == w[1].0), "{all:?}");
            }
        }
        slowest = slowest.max(begun.elapsed());
    }
    println!("{opened} of {round} opened, the slowest took {slowest:?}");
    assert!(opened > round / 10 && slowest < Duration::from_secs(20), "{opened} of {round}, {slowest:?}");
}

/// Nothing can be read, though the map says so.
struct Nothing(u64);

impl Source for Nothing {
    fn answer(&mut self, ask: &Ask, buf: &mut [u8], _: &Stop) -> Result<Say, Fault> {
        let good = Garbled { seed: 1, every: u64::MAX, speed: Speed::Slow };
        Ok(match ask {
            Ask::Map { .. } => Say::Map { ranges: vec![Mapped { start: 0, length: 1 << 60, state: State::Readable, label: None }], next: None },
            Ask::Read { .. } => {
                self.0 += 1;
                Say::Read { got: 0, reason: Reason::Unreadable, message: None }
            }
            _ => good.good(ask, buf),
        })
    }
}

#[test]
fn a_region_of_nothing_has_an_end() {
    let m = Memory::open(Box::new(Nothing(0)), "g:x", Vec::new(), None).unwrap();
    let (copied, holes) = m.copy(0, 1 << 60, false, None).unwrap();
    assert!(copied.is_empty());
    assert_eq!(holes.iter().map(|h| h.to - h.from).sum::<u64>(), 1 << 60);
    assert!(holes.len() <= 2, "{}", holes.len());
}

#[test]
fn addresses_as_people_write_them() {
    assert_eq!(addresses("0x10-0x20"), Some((16, 32)));
    assert_eq!(addresses("16+0x10"), Some((16, 32)));
    for bad in ["", "-", "5", "5-5", "6-5", "1+0", "0x-1", "0x+1-9", "+1+2", "-1-2", "18446744073709551615+1", "1-2-3"] {
        assert_eq!(addresses(bad), None, "{bad}");
    }
}
