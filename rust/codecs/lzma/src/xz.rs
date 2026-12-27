//! xz: streams of blocks, with a checksum on each and an index at the end.

use crate::filter::Filter;
use crate::lzma2::Lzma2;
use alloc::vec::Vec;
use pparse_codec::{Decoder, Error, Next, Out, Progress, Reader, malformed, put, truncated, unsupported};
use pparse_digest::{Crc32, Sha256, crc32, crc64};

pub const MAGIC: [u8; 6] = *b"\xfd7zXZ\0";
/// A record of the index, or anything else of the frame, is no longer.
const RECORD: usize = 20;

/// Bytes of a checksum, by its number.
pub fn check_size(id: u8) -> usize {
    match id & 15 {
        0 => 0,
        n => 4 << ((n - 1) / 3),
    }
}

/// Of what a block gives.
#[derive(Clone)]
enum Check {
    /// None, or one that is not known.
    None,
    Crc32(Crc32),
    Crc64(u64),
    Sha256(Sha256),
}

impl Check {
    fn new(id: u8) -> Check {
        match id {
            1 => Check::Crc32(Crc32::new()),
            4 => Check::Crc64(0),
            10 => Check::Sha256(Sha256::new()),
            _ => Check::None,
        }
    }

    fn update(&mut self, data: &[u8]) {
        match self {
            Check::None => {}
            Check::Crc32(c) => c.update(data),
            Check::Crc64(c) => *c = crc64(*c, data),
            Check::Sha256(c) => c.update(data),
        }
    }

    fn fits(&self, stored: &[u8]) -> bool {
        match self {
            Check::None => true,
            Check::Crc32(c) => c.value().to_le_bytes() == stored,
            Check::Crc64(c) => c.to_le_bytes() == stored,
            Check::Sha256(c) => c.finalize() == stored,
        }
    }

    fn save(&self, w: &mut Vec<u8>) {
        match self {
            Check::None => w.push(0),
            Check::Crc32(c) => {
                w.push(1);
                put(w, c.value().into());
            }
            Check::Crc64(c) => {
                w.push(4);
                put(w, *c);
            }
            Check::Sha256(c) => {
                w.push(10);
                w.extend_from_slice(&c.save());
            }
        }
    }

    fn read(r: &mut Reader) -> Option<Check> {
        Some(match r.u8()? {
            0 => Check::None,
            1 => Check::Crc32(Crc32::from_value(r.u64()? as u32)),
            4 => Check::Crc64(r.u64()?),
            _ => Check::Sha256(Sha256::load(&r.array()?)),
        })
    }
}

#[derive(Clone)]
struct Block {
    lzma: Lzma2,
    /// In the order that they are undone in, and what goes into them.
    filters: Vec<Filter>,
    inner: Out,
    check: Check,
    /// Bytes of the header, and what it says about the sizes.
    header: u64,
    stored: Option<u64>,
    plain: Option<u64>,
    used: u64,
    made: u64,
}

/// Blocks that were read, or records of the index: how many, and a checksum of their sizes.
#[derive(Clone, Copy, Default, PartialEq)]
struct Records {
    count: u64,
    sum: u64,
}

impl Records {
    fn add(&mut self, stored: u64, plain: u64) {
        self.count += 1;
        self.sum = crc64(crc64(self.sum, &stored.to_le_bytes()), &plain.to_le_bytes());
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum At {
    #[default]
    Stream,
    /// A block, or the index.
    Block,
    Body,
    Check,
    Index,
    Footer,
    Done,
}

const ATS: [At; 7] = [At::Stream, At::Block, At::Body, At::Check, At::Index, At::Footer, At::Done];

#[derive(Clone, Default)]
pub struct Xz {
    at: At,
    /// Only one block, and nothing around it.
    single: bool,
    /// The number of the checksum that blocks have.
    check: u8,
    streams: u64,
    block: Option<Block>,
    blocks: Records,
    /// The index so far: its records, how many there should be, its bytes and their checksum.
    index: Records,
    records: u64,
    size: u64,
    crc: u32,
}

const SHORT: Error = truncated("the data ends inside the stream");
const HEADER: Error = malformed("the header of a block is damaged");
const INDEX: Error = malformed("the index of a stream is damaged");

impl Xz {
    /// One block of a stream whose blocks have this checksum.
    pub fn block(check: u8) -> Option<Xz> {
        (check < 16).then(|| Xz { at: At::Block, single: true, check, ..Xz::default() })
    }

    fn stream(&mut self, data: &[u8], last: bool) -> Progress {
        if self.streams > 0 {
            // Zeros between streams, four at a time.
            let zeros = data.iter().take_while(|b| **b == 0).count();
            if zeros == data.len() && last {
                return if zeros % 4 == 0 { Ok((zeros, Next::Done)) } else { Err(truncated("the data ends inside the padding")) };
            }
            if zeros >= 4 {
                return Ok((zeros / 4 * 4, Next::Again));
            }
            // What follows the last stream is for the caller, who knows how much was used.
            if data.iter().zip(MAGIC).any(|(a, b)| *a != b) && (last || data.len() > 3) {
                return Ok((0, Next::Done));
            }
        }
        let Some(h) = data.first_chunk::<12>() else {
            let begins = MAGIC.starts_with(&data[..data.len().min(6)]);
            return if !last { Ok((0, Next::More(12))) } else if begins { Err(SHORT) } else { Err(malformed("it does not begin like an xz stream")) };
        };
        if h[..6] != MAGIC {
            return Err(malformed("it does not begin like an xz stream"));
        }
        if crc32(&h[6..8]).to_le_bytes() != h[8..] {
            return Err(malformed("the header of a stream is damaged"));
        }
        if h[6] != 0 || h[7] > 15 {
            return Err(unsupported("the stream uses something newer than what is known of xz"));
        }
        (self.check, self.at) = (h[7], At::Block);
        (self.blocks, self.index) = Default::default();
        Ok((12, Next::Again))
    }

    fn header(&mut self, data: &[u8], last: bool) -> Progress {
        let need = |n: usize| if last { Err(SHORT) } else { Ok((0, Next::More(n))) };
        let Some(&first) = data.first() else { return need(1) };
        if first == 0 && !self.single {
            (self.at, self.records, self.size, self.crc) = (At::Index, 0, 0, 0);
            return Ok((0, Next::Again));
        }
        let n = (usize::from(first) + 1) * 4;
        let Some(h) = data.get(..n) else { return need(n) };
        if first == 0 || crc32(&h[..n - 4]).to_le_bytes() != h[n - 4..] {
            return Err(HEADER);
        }
        let flags = h[1];
        if flags & 0x3c != 0 {
            return Err(unsupported("a block uses something newer than what is known of xz"));
        }
        let mut r = Reader::new(&h[2..n - 4]);
        let number = |r: &mut Reader| r.varint(63).ok().flatten().ok_or(HEADER);
        let stored = if flags & 0x40 != 0 { Some(number(&mut r)?) } else { None };
        let plain = if flags & 0x80 != 0 { Some(number(&mut r)?) } else { None };
        let mut filters = Vec::new();
        let mut lzma = None;
        for i in 0..=flags & 3 {
            let id = number(&mut r)?;
            let size = usize::try_from(number(&mut r)?).map_err(|_| HEADER)?;
            let props = r.take(size).ok_or(HEADER)?;
            if i < flags & 3 {
                filters.push(Filter::numbered(id, props).ok_or(unsupported("a block uses a filter that is not known"))?);
            } else if id == 0x21
                && let [b] = props
            {
                lzma = Some(Lzma2::new(*b).ok_or(HEADER)?);
            }
        }
        if r.data[r.pos..].iter().any(|b| *b != 0) {
            return Err(HEADER);
        }
        let lzma = lzma.ok_or(unsupported("a block uses a filter that is not known"))?;
        filters.reverse();
        self.block = Some(Block { lzma, filters, inner: Out::new(), check: Check::new(self.check), header: n as u64, stored, plain, used: 0, made: 0 });
        self.at = At::Body;
        Ok((n, Next::Again))
    }

    fn body(&mut self, data: &[u8], last: bool, out: &mut Out) -> Progress {
        let Some(b) = &mut self.block else { return Err(HEADER) };
        let start = out.len();
        let r = if b.filters.is_empty() {
            b.lzma.decode(data, last, out)
        } else {
            let r = b.lzma.decode(data, last, &mut b.inner);
            let mut piece = b.inner.take();
            let end = matches!(r, Ok((_, Next::Done)) | Err(_));
            for f in &mut b.filters {
                piece = f.push(&piece, end);
            }
            out.extend(&piece);
            r
        };
        b.check.update(out.since(start));
        b.made += (out.len() - start) as u64;
        let (used, next) = r?;
        b.used += used as u64;
        let next = match next {
            Next::Hole(n, e) => {
                if !b.filters.is_empty() {
                    return Err(e);
                }
                // The checksum would need what is lost.
                b.check = Check::None;
                b.made += n;
                Next::Hole(n, e)
            }
            Next::Done => {
                self.at = At::Check;
                Next::Again
            }
            next => next,
        };
        Ok((used, next))
    }

    fn check(&mut self, data: &[u8], last: bool) -> Progress {
        let Some(b) = &self.block else { return Err(HEADER) };
        let pad = (b.used.wrapping_neg() % 4) as usize;
        let n = pad + check_size(self.check);
        let Some(d) = data.get(..n) else { return if last { Err(SHORT) } else { Ok((0, Next::More(n))) } };
        if d[..pad].iter().any(|b| *b != 0) || b.stored.is_some_and(|n| n != b.used) || b.plain.is_some_and(|n| n != b.made) {
            return Err(malformed("a block does not have the size that it says"));
        }
        if !b.check.fits(&d[pad..]) {
            return Err(malformed("a block does not have the checksum that is stored with it"));
        }
        self.blocks.add(b.header + b.used + check_size(self.check) as u64, b.made);
        (self.block, self.at) = (None, if self.single { At::Done } else { At::Block });
        Ok((n, Next::Again))
    }

    fn index(&mut self, data: &[u8], last: bool) -> Progress {
        if data.len() < RECORD && !last {
            return Ok((0, Next::More(RECORD)));
        }
        let mut r = Reader::new(data);
        let number = |r: &mut Reader| r.varint(63).map_err(|()| INDEX)?.ok_or(SHORT);
        if self.size == 0 {
            r.take(1).ok_or(SHORT)?;
            self.records = number(&mut r)?;
            if self.records != self.blocks.count {
                return Err(INDEX);
            }
        }
        while self.index.count < self.records && (r.left() >= RECORD || last) && r.pos < 1 << 20 {
            let stored = number(&mut r)?;
            self.index.add(stored, number(&mut r)?);
        }
        if self.index.count < self.records || (r.left() < 7 && !last) {
            return self.indexed(&data[..r.pos]);
        }
        let pad = (self.size + r.pos as u64).wrapping_neg() % 4;
        if self.index != self.blocks || r.take(pad as usize).ok_or(SHORT)?.iter().any(|b| *b != 0) {
            return Err(INDEX);
        }
        let used = r.pos;
        let stored = r.u32().ok_or(SHORT)?;
        self.indexed(&data[..used])?;
        if stored != self.crc {
            return Err(INDEX);
        }
        self.at = At::Footer;
        Ok((used + 4, Next::Again))
    }

    fn indexed(&mut self, data: &[u8]) -> Progress {
        let mut c = Crc32::from_value(self.crc);
        c.update(data);
        self.crc = c.value();
        self.size += data.len() as u64;
        Ok((data.len(), if data.is_empty() { Next::More(RECORD) } else { Next::Again }))
    }

    fn footer(&mut self, data: &[u8], last: bool) -> Progress {
        let Some(f) = data.first_chunk::<12>() else { return if last { Err(SHORT) } else { Ok((0, Next::More(12))) } };
        let back = u64::from(u32::from_le_bytes([f[4], f[5], f[6], f[7]]));
        if crc32(&f[4..10]).to_le_bytes() != f[..4] || f[10..] != *b"YZ" || (back + 1) * 4 != self.size + 4 || f[8..10] != [0, self.check] {
            return Err(malformed("the end of a stream is damaged"));
        }
        (self.at, self.streams) = (At::Stream, self.streams + 1);
        Ok((12, Next::Again))
    }
}

impl Decoder for Xz {
    fn decode(&mut self, data: &[u8], last: bool, out: &mut Out) -> Progress {
        match self.at {
            At::Stream => self.stream(data, last),
            At::Block => self.header(data, last),
            At::Body => self.body(data, last, out),
            At::Check => self.check(data, last),
            At::Index => self.index(data, last),
            At::Footer => self.footer(data, last),
            At::Done => Ok((0, Next::Done)),
        }
    }

    fn boundary(&self) -> bool {
        match (&self.at, &self.block) {
            (At::Block, _) => true,
            (At::Body, Some(b)) => b.filters.is_empty() && b.lzma.boundary(),
            _ => false,
        }
    }

    fn save(&self, w: &mut Vec<u8>) {
        w.extend_from_slice(&[self.at as u8, self.single.into(), self.check, self.block.is_some().into()]);
        for n in [self.streams, self.blocks.count, self.blocks.sum, self.index.count, self.index.sum, self.records, self.size, self.crc.into()] {
            put(w, n);
        }
        let Some(b) = &self.block else { return };
        w.push(b.filters.len() as u8);
        b.filters.iter().for_each(|f| f.save(w));
        b.lzma.save(w);
        b.inner.save(w);
        b.check.save(w);
        w.extend_from_slice(&[b.stored.is_some().into(), b.plain.is_some().into()]);
        for n in [b.header, b.stored.unwrap_or(0), b.plain.unwrap_or(0), b.used, b.made] {
            put(w, n);
        }
    }

    fn load(&mut self, r: &mut Reader) -> Option<()> {
        self.at = *ATS.get(usize::from(r.u8()?))?;
        (self.single, self.check) = (r.u8()? == 1, r.u8()?);
        let block = r.u8()? == 1;
        self.streams = r.u64()?;
        self.blocks = Records { count: r.u64()?, sum: r.u64()? };
        self.index = Records { count: r.u64()?, sum: r.u64()? };
        (self.records, self.size, self.crc) = (r.u64()?, r.u64()?, r.u64()? as u32);
        self.block = None;
        if block {
            let n = r.u8()?;
            let filters = (0..n).map(|_| Filter::read(r)).collect::<Option<_>>()?;
            let mut lzma = Lzma2::new(0)?;
            lzma.load(r)?;
            let (inner, check) = (Out::load(r)?, Check::read(r)?);
            let (stored, plain) = (r.u8()? == 1, r.u8()? == 1);
            let header = r.u64()?;
            let stored = Some(r.u64()?).filter(|_| stored);
            let plain = Some(r.u64()?).filter(|_| plain);
            self.block = Some(Block { lzma, filters, inner, check, header, stored, plain, used: r.u64()?, made: r.u64()? });
        }
        Some(())
    }
}
