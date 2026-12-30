//! The decoder of LZMA symbols, and streams of nothing else: `.lzma` files and what 7z stores.

use alloc::vec::Vec;
use pparse_codec::{Decoder, Error, Fault, MAX_WINDOW, Next, Out, Progress, Reader, malformed, put, truncated};

/// No symbol takes more input.
const LONGEST: usize = 20;
/// How much output one call makes.
const PIECE: usize = 1 << 20;
const TOP: u32 = 1 << 24;

// Where the probabilities are.
const IS_REP: usize = 192;
const IS_REP0: usize = IS_REP + 12;
const IS_REP1: usize = IS_REP0 + 12;
const IS_REP2: usize = IS_REP1 + 12;
const IS_REP0_LONG: usize = IS_REP2 + 12;
const SLOT: usize = IS_REP0_LONG + 192;
const SPECIAL: usize = SLOT + 4 * 64;
const ALIGN: usize = SPECIAL + 115;
const LENGTH: usize = ALIGN + 16;
const REP_LENGTH: usize = LENGTH + 514;
const LITERAL: usize = REP_LENGTH + 514;

/// The bits of literal context, literal position and position, which are in one byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Props {
    pub lc: u8,
    pub lp: u8,
    pub pb: u8,
}

impl Props {
    pub fn new(b: u8) -> Option<Props> {
        (b < 225).then_some(Props { lc: b % 9, lp: b / 9 % 5, pb: b / 45 })
    }
}

/// The arithmetic decoder. Past the end of the data it reads zeros, and `at` is larger than the length of it.
pub struct Range<'a> {
    pub data: &'a [u8],
    pub at: usize,
    pub range: u32,
    pub code: u32,
}

impl<'a> Range<'a> {
    /// From the five bytes that a stream begins with, the first of which is 0.
    pub fn begin(data: &'a [u8]) -> Option<Range<'a>> {
        match data {
            [0, a, b, c, d, ..] => Some(Range { data, at: 5, range: !0, code: u32::from_be_bytes([*a, *b, *c, *d]) }),
            _ => None,
        }
    }

    pub fn short(&self) -> bool {
        self.at > self.data.len()
    }

    #[inline(always)]
    pub fn normalize(&mut self) {
        if self.range < TOP {
            self.range <<= 8;
            self.code = self.code << 8 | u32::from(self.data.get(self.at).copied().unwrap_or(0));
            self.at += 1;
        }
    }

    #[inline(always)]
    fn bit(&mut self, p: &mut u16) -> usize {
        self.normalize();
        let bound = (self.range >> 11) * u32::from(*p);
        if self.code < bound {
            self.range = bound;
            *p += (2048 - *p) >> 5;
            0
        } else {
            self.range -= bound;
            self.code -= bound;
            *p -= *p >> 5;
            1
        }
    }

    /// Bits that are as likely 0 as 1.
    fn direct(&mut self, n: u32) -> u32 {
        let mut v = 0;
        for _ in 0..n {
            self.normalize();
            self.range >>= 1;
            let one = self.code >= self.range;
            if one {
                self.code -= self.range;
            }
            v = v << 1 | u32::from(one);
        }
        v
    }

    fn tree(&mut self, p: &mut [u16], bits: u32) -> usize {
        let mut m = 1;
        for _ in 0..bits {
            m = m << 1 | self.bit(&mut p[m]);
        }
        m - (1 << bits)
    }

    fn reverse(&mut self, p: &mut [u16], bits: u32) -> u32 {
        let (mut m, mut v) = (1, 0);
        for i in 0..bits {
            let b = self.bit(&mut p[m]);
            m = m << 1 | b;
            v |= (b as u32) << i;
        }
        v
    }

    fn length(&mut self, p: &mut [u16], position: usize) -> usize {
        if self.bit(&mut p[0]) == 0 {
            2 + self.tree(&mut p[2 + position * 8..], 3)
        } else if self.bit(&mut p[1]) == 0 {
            10 + self.tree(&mut p[130 + position * 8..], 3)
        } else {
            18 + self.tree(&mut p[258..], 8)
        }
    }
}

enum Symbol {
    Byte(u8),
    /// So many bytes from `reps[0] + 1` back.
    Copy(usize),
    End,
}

/// How [`Core::run`] ended.
#[derive(PartialEq)]
pub enum Stop {
    /// There is as much output as was asked for.
    Full,
    /// Less input is left than a symbol can need, or the last one was cut.
    Input,
    /// The mark at the end of a stream.
    End,
}

/// What decoding goes on from.
#[derive(Clone)]
pub struct Core {
    probs: Vec<u16>,
    props: Props,
    state: usize,
    reps: [u32; 4],
    /// Bytes since the dictionary was empty.
    pub pos: u64,
    /// How far back it reaches.
    pub window: usize,
}

impl Default for Core {
    fn default() -> Self {
        Core { probs: Vec::new(), props: Props { lc: 0, lp: 0, pb: 0 }, state: 0, reps: [0; 4], pos: 0, window: 0 }
    }
}

impl Core {
    pub fn set(&mut self, props: Props) {
        self.props = props;
        self.reset();
    }

    /// Everything but the dictionary.
    pub fn reset(&mut self) {
        self.probs.clear();
        self.probs.resize(LITERAL + (768 << (self.props.lc + self.props.lp)), 1024);
        (self.state, self.reps) = (0, [0; 4]);
    }

    #[inline(always)]
    fn symbol(&mut self, r: &mut Range, out: &Out) -> Symbol {
        let p = &mut self.probs[..];
        let place = self.pos as usize & ((1 << self.props.pb) - 1);
        let state = self.state;
        if r.bit(&mut p[state * 16 + place]) == 0 {
            let before = if self.pos == 0 { 0 } else { out.back(1) };
            let context = ((self.pos as usize & ((1 << self.props.lp) - 1)) << self.props.lc) + (before as usize >> (8 - self.props.lc));
            let p = &mut p[LITERAL + 768 * context..][..768];
            let mut m = 1;
            if state >= 7 {
                let mut like = usize::from(out.back(self.reps[0] as usize + 1));
                let mut same = 0x100;
                while m < 0x100 {
                    like <<= 1;
                    let there = like & same;
                    let b = r.bit(&mut p[same + there + m]);
                    m = m << 1 | b;
                    same &= if b == 1 { like } else { !like };
                }
            } else {
                while m < 0x100 {
                    m = m << 1 | r.bit(&mut p[m]);
                }
            }
            self.state = if state < 4 { 0 } else if state < 10 { state - 3 } else { state - 6 };
            return Symbol::Byte(m as u8);
        }
        if r.bit(&mut p[IS_REP + state]) == 0 {
            let n = r.length(&mut p[LENGTH..REP_LENGTH], place);
            let slot = r.tree(&mut p[SLOT + (n - 2).min(3) * 64..], 6) as u32;
            let far = if slot < 4 {
                slot
            } else {
                let bits = (slot >> 1) - 1;
                let base = (2 | slot & 1) << bits;
                if slot < 14 {
                    base + r.reverse(&mut p[SPECIAL + (base - slot) as usize..], bits)
                } else {
                    base.wrapping_add(r.direct(bits - 4) << 4).wrapping_add(r.reverse(&mut p[ALIGN..], 4))
                }
            };
            self.reps = [far, self.reps[0], self.reps[1], self.reps[2]];
            if far == !0 {
                return Symbol::End;
            }
            self.state = if state < 7 { 7 } else { 10 };
            return Symbol::Copy(n);
        }
        if r.bit(&mut p[IS_REP0 + state]) == 0 {
            if r.bit(&mut p[IS_REP0_LONG + state * 16 + place]) == 0 {
                self.state = if state < 7 { 9 } else { 11 };
                return Symbol::Copy(1);
            }
        } else if r.bit(&mut p[IS_REP1 + state]) == 0 {
            self.reps.swap(0, 1);
        } else if r.bit(&mut p[IS_REP2 + state]) == 0 {
            self.reps[..3].rotate_right(1);
        } else {
            self.reps.rotate_right(1);
        }
        self.state = if state < 7 { 8 } else { 11 };
        Symbol::Copy(r.length(&mut p[REP_LENGTH..LITERAL], place))
    }

    /// Make at least `n` bytes, to the end of a match, but no more than `most`. With `last` the input is used to its last byte.
    pub fn run(&mut self, r: &mut Range, out: &mut Out, n: u64, most: u64, last: bool) -> Result<Stop, Error> {
        let (goal, end) = (self.pos + n, self.pos + most);
        while self.pos < goal {
            // One byte more than a symbol, for what follows the last one.
            if !last && r.data.len() < r.at + LONGEST + 1 {
                return Ok(Stop::Input);
            }
            let s = self.symbol(r, out);
            if r.short() {
                return Ok(Stop::Input);
            }
            match s {
                Symbol::Byte(b) => {
                    out.push(b);
                    self.pos += 1;
                }
                Symbol::Copy(n) => {
                    let far = self.reps[0] as usize + 1;
                    if far as u64 > self.pos {
                        return Err(malformed("the data refers to before the beginning"));
                    }
                    if far > self.window {
                        return Err(if self.window < MAX_WINDOW { malformed("the data refers to outside its dictionary") } else { (Fault::Limit, "the data needs a larger dictionary than is allowed") });
                    }
                    if n as u64 > end - self.pos {
                        return Err(malformed("the data is longer than it says"));
                    }
                    if !out.copy(far, n) {
                        return Err(malformed("the data refers to before the beginning"));
                    }
                    self.pos += n as u64;
                }
                Symbol::End => return Ok(Stop::End),
            }
        }
        Ok(Stop::Full)
    }

    /// Whether the next symbol is the mark at the end.
    fn ends(&mut self, r: &mut Range, out: &Out) -> bool {
        matches!(self.symbol(r, out), Symbol::End)
    }

    pub fn save(&self, w: &mut Vec<u8>) {
        w.extend_from_slice(&[self.props.lc, self.props.lp, self.props.pb, self.state as u8]);
        self.reps.iter().for_each(|r| put(w, (*r).into()));
        put(w, self.pos);
        put(w, self.window as u64);
        put(w, self.probs.len() as u64);
        self.probs.iter().for_each(|p| w.extend_from_slice(&p.to_le_bytes()));
    }

    pub fn load(&mut self, r: &mut Reader) -> Option<()> {
        self.props = Props { lc: r.u8()?, lp: r.u8()?, pb: r.u8()? };
        self.state = r.u8()?.into();
        for rep in &mut self.reps {
            *rep = r.u64()? as u32;
        }
        (self.pos, self.window) = (r.u64()?, r.size()?);
        let n = r.size()?;
        let Props { lc, lp, pb } = self.props;
        let fits = lc < 9 && lp < 5 && pb < 5 && self.state < 12 && (n == 0 || n == LITERAL + (768 << (lc + lp)));
        self.probs = r.take(n.checked_mul(2)?)?.chunks_exact(2).map(|p| u16::from_le_bytes([p[0], p[1]])).collect();
        fits.then_some(())
    }
}

/// One LZMA stream.
#[derive(Clone)]
pub struct Lzma {
    core: Core,
    /// A `.lzma` file, whose header has not been read.
    header: bool,
    /// Its first byte says what it is, and nothing marks its end.
    micro: bool,
    /// The range decoder, once it began.
    range: Option<(u32, u32)>,
    /// How much is still to come, if that is known.
    left: Option<u64>,
}

impl Lzma {
    /// As it is in a `.lzma` file, behind 13 bytes that describe it.
    pub fn alone() -> Lzma {
        Lzma { core: Core::default(), header: true, micro: false, range: None, left: None }
    }

    /// The five bytes that describe it, and how long the text is.
    pub fn raw(props: &[u8], size: Option<u64>) -> Option<Lzma> {
        let mut s = Lzma { header: false, ..Lzma::alone() };
        s.begin(props.try_into().ok()?, size)?;
        Some(s)
    }

    /// MicroLZMA, as EROFS has it: the first byte, which would be 0, is the inverse of the one that describes the stream. How large its dictionary is and how long the text is, others have to say.
    pub fn micro(dictionary: u32, size: u64) -> Lzma {
        let mut s = Lzma { header: false, micro: true, ..Lzma::alone() };
        s.core.window = (dictionary.max(4096) as usize).min(MAX_WINDOW);
        s.left = Some(size);
        s
    }

    fn begin(&mut self, b: &[u8; 5], size: Option<u64>) -> Option<()> {
        self.core.set(Props::new(b[0])?);
        let window = u32::from_le_bytes([b[1], b[2], b[3], b[4]]).max(4096) as usize;
        self.core.window = window.min(MAX_WINDOW);
        self.left = size;
        Some(())
    }
}

impl Decoder for Lzma {
    fn decode(&mut self, data: &[u8], last: bool, out: &mut Out) -> Progress {
        let need = |n: usize| if last { Err(truncated("the data ends inside the stream")) } else { Ok((0, Next::More(n))) };
        if self.header {
            let Some((props, size)) = data.first_chunk::<13>().and_then(|b| Some((b.first_chunk::<5>()?, Reader::new(&b[5..]).u64()?))) else { return need(13) };
            self.begin(props, Some(size).filter(|n| *n != !0)).ok_or(malformed("it does not begin like an lzma stream"))?;
            self.header = false;
            return Ok((13, Next::Again));
        }
        out.set_window(self.core.window);
        let mut r = match self.range {
            Some((range, code)) => Range { data, at: 0, range, code },
            None if data.len() < 5 => return need(5),
            None if self.micro => {
                self.core.set(Props::new(!data[0]).ok_or(malformed("it does not begin like a MicroLZMA stream"))?);
                Range { data, at: 5, range: !0, code: u32::from_be_bytes([data[1], data[2], data[3], data[4]]) }
            }
            None => Range::begin(data).ok_or(malformed("it does not begin like an lzma stream"))?,
        };
        let left = self.left.unwrap_or(!0 - self.core.pos);
        if left > 0 {
            let n = left.min(PIECE as u64);
            let before = self.core.pos;
            let stop = self.core.run(&mut r, out, n, left, last)?;
            let made = self.core.pos - before;
            if let Some(left) = &mut self.left {
                *left -= made;
            }
            self.range = Some((r.range, r.code));
            return match stop {
                Stop::Full => Ok((r.at, Next::Again)),
                Stop::Input if last => Err(truncated("the data ends inside the stream")),
                Stop::Input => Ok((r.at, Next::More(LONGEST + 1))),
                Stop::End if self.left.is_some_and(|n| n > 0) => Err(malformed("the stream is shorter than it says")),
                Stop::End => finish(r),
            };
        }
        if self.micro {
            return Ok((r.at.min(data.len()), Next::Done));
        }
        // All is there. A mark may follow even so.
        if data.len() <= LONGEST && !last {
            return need(LONGEST + 1);
        }
        r.normalize();
        if r.short() {
            return need(LONGEST + 1);
        }
        if r.code == 0 {
            return Ok((r.at, Next::Done));
        }
        let ends = self.core.ends(&mut r, out);
        if ends || r.short() { finish(r) } else { Err(malformed("the stream is longer than it says")) }
    }

    fn save(&self, w: &mut Vec<u8>) {
        self.core.save(w);
        w.extend_from_slice(&[u8::from(self.header) | u8::from(self.micro) << 1, self.range.is_some().into(), self.left.is_some().into()]);
        let (range, code) = self.range.unwrap_or_default();
        for n in [range.into(), code.into(), self.left.unwrap_or(0)] {
            put(w, n);
        }
    }

    fn load(&mut self, r: &mut Reader) -> Option<()> {
        self.core.load(r)?;
        let (kind, begun, sized) = (r.u8()?, r.u8()? == 1, r.u8()? == 1);
        let (range, code, left) = (r.u64()? as u32, r.u64()? as u32, r.u64()?);
        (self.header, self.micro, self.range, self.left) = (kind & 1 != 0, kind & 2 != 0, begun.then_some((range, code)), sized.then_some(left));
        Some(())
    }
}

/// Behind the mark, the decoder is at rest. (There were enough bytes for one more symbol, or these are the last ones.)
fn finish(mut r: Range) -> Progress {
    r.normalize();
    if r.short() {
        return Err(truncated("the data ends inside the stream"));
    }
    if r.code == 0 { Ok((r.at, Next::Done)) } else { Err(malformed("the stream does not end as it should")) }
}
