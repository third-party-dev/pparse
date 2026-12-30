//! How long a frame is. It doesn't say, so its bits are passed from one sample to the next (RFC 9639, 9), but no sample is made of them.

/// Bits that begin at one. A read behind the end is `None`.
struct Bits<'a> {
    data: &'a [u8],
    at: u64,
}

impl Bits<'_> {
    fn has(&self, n: u64) -> Option<u64> {
        self.at.checked_add(n).filter(|e| *e <= self.data.len() as u64 * 8)
    }
    fn skip(&mut self, n: u64) -> Option<()> {
        self.at = self.has(n)?;
        Some(())
    }
    /// The next bits with zeros behind them: 57 of them at least are right, if there are so many.
    fn peek(&self) -> u64 {
        let from = (self.at / 8) as usize;
        let mut b = [0; 8];
        match self.data.get(from..from + 8) {
            Some(d) => b.copy_from_slice(d),
            None => {
                let d = self.data.get(from..).unwrap_or(&[]);
                b[..d.len()].copy_from_slice(d);
            }
        }
        u64::from_be_bytes(b) << (self.at % 8)
    }
    /// At most 32.
    fn get(&mut self, n: u64) -> Option<u64> {
        let v = if n == 0 { 0 } else { self.peek() >> (64 - n) };
        self.skip(n)?;
        Some(v)
    }
    /// The zeros in front of a one, which is passed, too.
    fn zeros(&mut self) -> Option<u64> {
        let mut n = 0;
        loop {
            let v = self.peek();
            if v != 0 {
                let z = u64::from(v.leading_zeros());
                self.skip(z + 1)?;
                return Some(n + z);
            }
            n += 56;
            self.skip(56)?;
        }
    }
}

const fn table(poly: u16) -> [u16; 256] {
    let mut t = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut v = (i as u16) << 8;
        let mut n = 0;
        while n < 8 {
            v = if v & 0x8000 == 0 { v << 1 } else { v << 1 ^ poly };
            n += 1;
        }
        t[i] = v;
        i += 1;
    }
    t
}

/// The one of 8 bits is in the upper half of its table.
static CRC16: [u16; 256] = table(0x8005);
static CRC8: [u16; 256] = table(0x0700);

fn crc16(b: &[u8]) -> u16 {
    b.iter().fold(0, |v, c| v << 8 ^ CRC16[usize::from((v >> 8) as u8 ^ c)])
}

fn crc8(b: &[u8]) -> u8 {
    b.iter().fold(0, |v, c| (CRC8[usize::from(v ^ c)] >> 8) as u8)
}

#[derive(Debug, PartialEq)]
pub enum Frame {
    /// Its length, its samples, and whether its sum is right.
    Is(u64, u64, bool),
    /// More bytes are needed.
    Short,
    No,
}

/// What the head says: its length in bits, the samples, the channels, a channel that has a bit more, and the bits of a sample.
struct Head {
    end: u64,
    samples: u64,
    channels: u64,
    wide: Option<u64>,
    bits: u64,
}

fn head(b: &[u8], bits: u64) -> Result<Option<Head>, ()> {
    if b.len() < 5 {
        return if b.is_empty() || (b[0] == 0xff && b.get(1).is_none_or(|c| c & 0xfe == 0xf8)) { Ok(None) } else { Err(()) };
    }
    let (size, rate, mode, form) = (b[2] >> 4, b[2] & 15, b[3] >> 4, b[3] >> 1 & 7);
    if b[0] != 0xff || b[1] & 0xfe != 0xf8 || size == 0 || rate == 15 || mode > 10 || form == 3 || b[3] & 1 != 0 {
        return Err(());
    }
    // The number of the frame or of its first sample, as UTF-8 writes one, in up to 7 bytes.
    let more = match b[4].leading_ones() {
        0 => 0,
        n @ 2..=7 => n as usize - 1,
        _ => return Err(()),
    };
    let at = 5 + more;
    let long = match size { 6 => 1, 7 => 2, _ => 0 };
    let n = at + long + match rate { 12 => 1, 13 | 14 => 2, _ => 0 };
    let Some(sum) = b.get(n) else { return Ok(None) };
    if b[5..at].iter().any(|c| c & 0xc0 != 0x80) || crc8(&b[..n]) != *sum {
        return Err(());
    }
    let samples = match size {
        1 => 192,
        2..=5 => 576 << (size - 2),
        6 => u64::from(b[at]) + 1,
        7 => u64::from(u16::from_be_bytes([b[at], b[at + 1]])) + 1,
        _ => 256 << (size - 8),
    };
    // Of two channels one can be the difference.
    let (channels, wide) = match mode { 8 | 10 => (2, Some(1)), 9 => (2, Some(0)), _ => (u64::from(mode) + 1, None) };
    let bits = [bits, 8, 12, 0, 16, 20, 24, 32][usize::from(form)];
    Ok(Some(Head { end: (n as u64 + 1) * 8, samples, channels, wide, bits }))
}

/// Whether a frame begins here.
pub fn begins(b: &[u8]) -> bool {
    matches!(head(b, 16), Ok(Some(_)))
}

/// `None`: it isn't all there. An error: there is no such one.
fn residual(b: &mut Bits, samples: u64, order: u64) -> Option<Result<(), ()>> {
    let method = b.get(2)?;
    let parts = b.get(4)?;
    let each = samples >> parts;
    if method > 1 || each << parts != samples || each < order {
        return Some(Err(()));
    }
    let width = 4 + method;
    for part in 0..1u64 << parts {
        let n = each - if part == 0 { order } else { 0 };
        let k = b.get(width)?;
        if k == (1 << width) - 1 {
            let raw = b.get(5)?;
            b.skip(n * raw)?;
            continue;
        }
        for _ in 0..n {
            b.zeros()?;
            b.skip(k)?;
        }
    }
    Some(Ok(()))
}

fn channel(b: &mut Bits, samples: u64, bits: u64) -> Option<Result<(), ()>> {
    let head = b.get(8)?;
    let kind = head >> 1 & 63;
    if head & 0x80 != 0 {
        return Some(Err(()));
    }
    let wasted = if head & 1 == 0 { 0 } else { b.zeros()? + 1 };
    if wasted >= bits {
        return Some(Err(()));
    }
    let bits = bits - wasted;
    let order = match kind {
        0 => return b.skip(bits).map(Ok),
        1 => return b.skip(bits * samples).map(Ok),
        8..=12 => kind - 8,
        32.. => kind - 31,
        _ => return Some(Err(())),
    };
    if order > samples {
        return Some(Err(()));
    }
    b.skip(order * bits)?;
    if kind >= 32 {
        let precision = b.get(4)? + 1;
        if precision == 16 {
            return Some(Err(()));
        }
        b.skip(5 + order * precision)?;
    }
    residual(b, samples, order)
}

/// The frame at the start of these bytes. `bits` are those of a sample, if the frame doesn't say it.
pub fn frame(data: &[u8], bits: u64) -> Frame {
    let h = match head(data, bits) {
        Err(()) => return Frame::No,
        Ok(None) => return Frame::Short,
        Ok(Some(h)) => h,
    };
    let mut b = Bits { data, at: h.end };
    for c in 0..h.channels {
        match channel(&mut b, h.samples, h.bits + u64::from(h.wide == Some(c))) {
            None => return Frame::Short,
            Some(Err(())) => return Frame::No,
            Some(Ok(())) => {}
        }
    }
    let end = b.at.div_ceil(8) + 2;
    match data.get(..end as usize) {
        None => Frame::Short,
        Some(all) => Frame::Is(end, h.samples, crc16(all) == 0),
    }
}
