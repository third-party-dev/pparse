//! The elements of a dataset that is stored in chunks, one after another as if it were not (`dat+hdf5:/`).
//!
//! The input is the file, the parameters say where the dataset's object header is. The output is made in pieces of
//! whole rows of chunks where they are small enough, else of 16 MiB: the chunks a piece needs are read a few at a
//! time, decoded and copied to where they belong. Each piece can be made without the ones before it.
//! Elements that were never written have the dataset's fill value.

use alloc::vec;
use alloc::vec::Vec;
use pparse_deflate::{Format, Inflater, Status as Z};
use pparse_sdk::cbor::Value;
use pparse_sdk::msg::*;
use pparse_sdk::pool::*;
use pparse_sdk::reads::Reads;

use crate::dataset::*;
use crate::file::*;

const SMALL: u64 = 4 << 20;
const PIECE: u64 = 16 << 20;
/// Of stored chunks that are decoded in one step.
const BATCH: u64 = 8 << 20;
const MAX_CHUNK: u64 = 256 << 20;
const MAX_STORED: u64 = 32 << 20;
const R_INDEX: u64 = 1;
const R_DATA: u64 = 2;

pub struct Params {
    pub sizes: Sizes,
    pub object: u64,
}

impl Params {
    pub fn pv(&self) -> PV {
        PV::map(vec![("name", PV::Str("hdf5")), ("object", PV::int(self.object)), ("base", PV::int(self.sizes.base)), ("sizes", PV::List(vec![PV::int(self.sizes.o), PV::int(self.sizes.l)]))])
    }
    pub fn decode(v: &Value) -> Option<Params> {
        let Value::Map(m) = v else { return None };
        let int = |v: &Value| if let Value::Int(n) = v { u64::try_from(*n).ok() } else { None };
        let find = |key: &str| m.iter().find(|(k, _)| *k == Value::Text(key)).map(|(_, v)| v);
        let Value::List(s) = find("sizes")? else { return None };
        let (o, l) = (int(s.first()?)?, int(s.get(1)?)?);
        let good = |n| matches!(n, 2 | 4 | 8);
        (good(o) && good(l)).then_some(Params { sizes: Sizes { base: int(find("base")?)?, o, l }, object: int(find("object")?)? })
    }
}

#[derive(Default)]
struct St {
    /// How much was made.
    pos: u64,
    /// The next piece, and how many of its chunks are in it.
    piece: Vec<u8>,
    done: u64,
    index: Reads,
    data: Reads,
}

impl St {
    fn decode(v: &Value) -> Option<St> {
        match v {
            Value::Null => Some(St::default()),
            Value::Int(n) => Some(St { pos: u64::try_from(*n).ok()?, ..St::default() }),
            _ => {
                let mut r = StateReader::new(v, "d")?;
                Some(St { pos: r.u64()?, done: r.u64()?, piece: r.chunks()?, index: Reads::read(&mut r)?, data: Reads::read(&mut r)? })
            }
        }
    }
    fn encode(&self, pool: &mut Pool) -> PV {
        if self.piece.is_empty() && self.index.size() == 0 {
            return PV::int(self.pos);
        }
        PV::List(vec![PV::Str("d"), PV::int(self.pos), PV::int(self.done), pool.chunks(&self.piece), self.index.encode(pool), self.data.encode(pool)])
    }
}

/// Undo a chunk's filters. `size` is what comes out.
fn unfilter(d: &Dataset, chunk: &Chunk, stored: &[u8], size: u64) -> Res<Vec<u8>> {
    let mut b = stored.to_vec();
    let raw = d.is_raw(chunk);
    for (i, f) in d.filters.iter().enumerate().rev() {
        if raw || i < 32 && chunk.mask & 1 << i != 0 {
            continue;
        }
        b = match f.id {
            // A checksum may still follow.
            1 => inflate(&b, size as usize + 4)?,
            2 => unshuffle(&b, f.values.first().copied().unwrap_or(d.ty.size())),
            3 => {
                let Some(n) = b.len().checked_sub(4) else { return bad("a chunk is shorter than its checksum") };
                let sum = uint(&b[n..]) as u32;
                b.truncate(n);
                // Versions before 1.6.3 swapped the bytes of each half on some computers.
                let own = fletcher32(&b);
                if own != sum && (own.rotate_left(16).swap_bytes() != sum) {
                    return bad("the checksum of a chunk does not match");
                }
                b
            }
            // What comes out of these is a whole chunk: a checksum is never inside them.
            4 => crate::filters::szip(&b, &f.values, size)?,
            5 => crate::filters::nbit(&b, &f.values, size)?,
            6 => crate::filters::scaleoffset(&b, &f.values, size)?,
            32000 => lzf(&b, size as usize + 4)?,
            _ => return unsupported("the chunks are compressed in a way that is not supported"),
        };
    }
    if b.len() as u64 == size { Ok(b) } else { bad("a chunk does not have the size it should") }
}

fn inflate(b: &[u8], most: usize) -> Res<Vec<u8>> {
    let mut out = vec![0; most];
    let p = Inflater::new(Format::Zlib).inflate(b, &mut out);
    match p.status {
        Z::Done => {
            out.truncate(p.produced);
            Ok(out)
        }
        Z::OutputFull => bad("a chunk is longer than it should be"),
        _ => bad("a chunk has invalid deflate data"),
    }
}

fn unshuffle(b: &[u8], size: u64) -> Vec<u8> {
    let size = size.min(b.len() as u64) as usize;
    if size < 2 {
        return b.to_vec();
    }
    let n = b.len() / size;
    let mut out = b.to_vec();
    for (k, plane) in b[..n * size].chunks_exact(n).enumerate() {
        for (i, x) in plane.iter().enumerate() {
            out[i * size + k] = *x;
        }
    }
    out
}

fn fletcher32(b: &[u8]) -> u32 {
    let (mut a, mut s) = (0u32, 0u32);
    let fold = |n: u32| (n & 0xffff) + (n >> 16);
    for part in b.chunks(720) {
        for w in part.chunks(2) {
            a += (w[0] as u32) << 8 | w.get(1).copied().unwrap_or(0) as u32;
            s += a;
        }
        (a, s) = (fold(a), fold(s));
    }
    fold(s) << 16 | fold(a)
}

/// LZF, the fast filter that comes with h5py.
fn lzf(b: &[u8], most: usize) -> Res<Vec<u8>> {
    let mut out: Vec<u8> = Vec::new();
    let mut c = Cur::new(b);
    while c.left() > 0 {
        let head = c.u(1)?;
        if head < 32 {
            out.extend_from_slice(c.take(head + 1)?);
        } else {
            let mut n = head >> 5;
            if n == 7 {
                n += c.u(1)?;
            }
            let back = ((head & 31) << 8 | c.u(1)?) as usize + 1;
            let Some(from) = out.len().checked_sub(back) else { return bad("a chunk has invalid lzf data") };
            for i in 0..n as usize + 2 {
                out.push(out[from + i]);
            }
        }
        if out.len() > most {
            return bad("a chunk is longer than it should be");
        }
    }
    Ok(out)
}

/// The rows of a chunk that lie in `[from, from + piece)` of the output, copied there.
fn place(d: &Dataset, chunk: &Chunk, b: &[u8], from: u64, piece: &mut [u8]) {
    let (dims, shape, size) = (&d.space.dims, d.chunk_shape(), d.ty.size());
    let last = dims.len() - 1;
    let start = |k: usize| chunk.index[k] * shape[k];
    let count = |k: usize| shape[k].min(dims[k] - start(k));
    let row = count(last) * size;
    let mut at: Vec<u64> = dims.iter().map(|_| 0).collect();
    loop {
        let (mut to, mut src) = (0, 0);
        for k in 0..=last {
            to = to * dims[k] + start(k) + at[k];
            src = src * shape[k] + at[k];
        }
        let (to, src) = (to * size, src * size);
        let (a, z) = (to.max(from), (to + row).min(from + piece.len() as u64));
        if a < z {
            let s = (src + a - to) as usize;
            piece[(a - from) as usize..(z - from) as usize].copy_from_slice(&b[s..s + (z - a) as usize]);
        }
        let mut k = last;
        loop {
            if k == 0 {
                return;
            }
            k -= 1;
            at[k] += 1;
            if at[k] < count(k) {
                break;
            }
            at[k] = 0;
        }
    }
}

/// The output bytes that a chunk's first and last elements are at.
fn extent(d: &Dataset, chunk: &Chunk) -> (u64, u64) {
    let (mut a, mut z) = (0, 0);
    for ((i, c), n) in chunk.index.iter().zip(d.chunk_shape()).zip(&d.space.dims) {
        a = a * n + i * c;
        z = z * n + ((i + 1).saturating_mul(*c)).min(*n) - 1;
    }
    (a * d.ty.size(), (z + 1) * d.ty.size())
}

fn run(p: &Params, st: &mut St, input: &Input, pool: &mut Pool, ops: &mut Vec<POp>, asks: &mut Vec<PReq>) -> Res<PStatus> {
    let end = input.span.offset.saturating_add(input.span.length);
    st.index.take(input, R_INDEX, end);
    st.data.take(input, R_DATA, end);
    let f = File::new(&st.index, p.sizes);
    let find = || -> Res<_> {
        let d = Dataset::parse(&f, &messages(&f, p.object)?)?;
        if st.pos >= d.length {
            return Ok(None);
        }
        // Whole rows of chunks, if they are not too large.
        let row = d.space.dims[1.min(d.space.dims.len())..].iter().product::<u64>() * d.ty.size();
        let band = d.chunk_shape().first().map_or(SMALL, |n| n.saturating_mul(row)).max(1);
        let unit = if band <= SMALL { SMALL / band * band } else { band.min(PIECE) };
        // A piece ends where a row of chunks does.
        let until = if band > SMALL { (st.pos / band + 1).saturating_mul(band) } else { u64::MAX };
        let end = (st.pos + unit).min(until).min(d.length);
        let rows = |at: u64| at / band;
        let mut chunks = d.chunks(&f, rows(st.pos), rows(end - 1))?;
        chunks.retain(|c| {
            let (a, z) = extent(&d, c);
            a < end && z > st.pos
        });
        Ok(Some((d, end, chunks)))
    };
    let (d, end, chunks) = match find() {
        Ok(Some(found)) => found,
        Ok(None) => return Ok(PStatus::Done(input.span.length)),
        Err(E::Need) => {
            asks.push(st.index.request(input, R_INDEX));
            return Ok(PStatus::Wait);
        }
        Err(e) => return Err(e),
    };
    if st.piece.is_empty() {
        st.piece = vec![0; (end - st.pos) as usize];
        if d.fill.iter().any(|b| *b != 0) {
            // A piece may begin inside an element.
            let n = d.fill.len();
            st.piece.iter_mut().zip(d.fill.iter().cycle().skip((st.pos % n as u64) as usize)).for_each(|(b, f)| *b = *f);
        }
    }
    let size = if chunks.is_empty() { 0 } else { d.chunk_size()? };
    if size > MAX_CHUNK {
        return limit("a chunk is larger than 256 MiB");
    }
    let mut batch = Vec::new();
    let mut stored = 0;
    for c in &chunks[(st.done as usize).min(chunks.len())..] {
        if c.size > MAX_STORED {
            return limit("a chunk takes more than 32 MiB in the file");
        }
        stored += c.size;
        if stored > BATCH && !batch.is_empty() {
            break;
        }
        batch.push((c, st.data.get(c.at, c.size)));
    }
    if st.data.waits() {
        asks.push(st.data.request(input, R_DATA));
        return Ok(PStatus::Wait);
    }
    for (c, b) in &batch {
        let b = unfilter(&d, c, (*b)?, size)?;
        place(&d, c, &b, st.pos, &mut st.piece);
    }
    st.done += batch.len() as u64;
    drop(batch);
    st.data.clear();
    if st.done < chunks.len() as u64 {
        return Ok(PStatus::Again);
    }
    st.pos = end;
    st.done = 0;
    st.index.clear();
    let data = pool.add(core::mem::take(&mut st.piece));
    ops.push(POp::Emit { data, checkpoint: Some((input.span.offset, PV::int(end))) });
    Ok(if end == d.length { PStatus::Done(input.span.length) } else { PStatus::Again })
}

pub fn step<'a>(p: &Params, input: &Input, pool: &'a mut Pool) -> Output<'a> {
    pool.clear();
    let (mut ops, mut requests) = (Vec::new(), Vec::new());
    let (state, status) = match St::decode(&input.state) {
        None => (PV::Null, PStatus::Failed(ErrorCode::Internal, "unknown state")),
        Some(mut st) => match run(p, &mut st, input, pool, &mut ops, &mut requests) {
            Ok(status) => (st.encode(pool), status),
            Err(E::Bad(code, message)) => (PV::Null, PStatus::Failed(code, message)),
            Err(_) => (PV::Null, PStatus::Failed(ErrorCode::Truncated, "the file ends before the data of a chunk")),
        },
    };
    Plan { state: Some(state), ops, requests, status }.build(pool)
}
