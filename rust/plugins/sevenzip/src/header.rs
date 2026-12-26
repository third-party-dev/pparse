//! The header of a 7z archive (7zFormat.txt of 7-Zip): how the data is packed, and the files.

use alloc::string::String;
use alloc::vec::Vec;

pub type Res<T> = Result<T, &'static str>;

const CUT: &str = "the header ends inside a structure";

// Properties.
const END: u8 = 0;
const HEADER: u8 = 1;
const ARCHIVE: u8 = 2;
const MORE_STREAMS: u8 = 3;
const STREAMS: u8 = 4;
const FILES: u8 = 5;
const PACK: u8 = 6;
const UNPACK: u8 = 7;
const SUBSTREAMS: u8 = 8;
const SIZE: u8 = 9;
const CRC: u8 = 10;
const FOLDER: u8 = 11;
const UNPACK_SIZE: u8 = 12;
const COUNTS: u8 = 13;
const EMPTY_STREAM: u8 = 14;
const EMPTY_FILE: u8 = 15;
const ANTI: u8 = 16;
const NAMES: u8 = 17;
const MTIME: u8 = 20;
const ATTRIBUTES: u8 = 21;
pub const ENCODED: u8 = 23;

pub struct Coder {
    pub method: Vec<u8>,
    pub props: Vec<u8>,
    inputs: usize,
    outputs: usize,
}

pub struct Folder {
    pub coders: Vec<Coder>,
    /// (input, output) that are connected.
    pairs: Vec<(usize, usize)>,
    /// The inputs that are read from the file.
    packed: Vec<usize>,
    /// Of each output.
    sizes: Vec<u64>,
    pub crc: Option<u32>,
    /// Where its packed data is, behind the first header, if it is in one piece.
    pub pack: Option<(u64, u64)>,
    /// (length, crc32) of the files in it.
    pub streams: Vec<(u64, Option<u32>)>,
}

impl Folder {
    /// How long its data is: of the output that goes nowhere.
    pub fn size(&self) -> Option<u64> {
        let mut free = (0..self.sizes.len()).filter(|o| self.pairs.iter().all(|(_, p)| p != o));
        match (free.next(), free.next()) {
            (Some(o), None) => Some(self.sizes[o]),
            _ => None,
        }
    }

    /// The coders in the order that data goes through them, with the length behind each. `None` if they are no chain.
    pub fn chain(&self) -> Option<Vec<(&Coder, u64)>> {
        let ([first], true) = (&self.packed[..], self.coders.iter().all(|c| c.inputs == 1 && c.outputs == 1)) else { return None };
        let mut out = Vec::new();
        let mut at = Some(*first);
        while let Some(i) = at.filter(|_| out.len() < self.coders.len()) {
            out.push((self.coders.get(i)?, *self.sizes.get(i)?));
            at = self.pairs.iter().find(|(_, from)| *from == i).map(|(to, _)| *to);
        }
        (at.is_none() && out.len() == self.coders.len()).then_some(out)
    }
}

#[derive(Default)]
pub struct File {
    pub name: Vec<u8>,
    pub empty_stream: bool,
    pub empty_file: bool,
    pub anti: bool,
    /// 100 ns since 1601.
    pub mtime: Option<u64>,
    pub attributes: Option<u32>,
    /// The folder it is in, where in the data of that, and its (length, crc32).
    pub place: Option<(usize, u64, (u64, Option<u32>))>,
}

#[derive(Default)]
pub struct Header {
    pub folders: Vec<Folder>,
    pub files: Vec<File>,
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: u64) -> Res<&'a [u8]> {
        let (a, b) = usize::try_from(n).ok().and_then(|n| self.0.split_at_checked(n)).ok_or(CUT)?;
        self.0 = b;
        Ok(a)
    }

    fn byte(&mut self) -> Res<u8> {
        Ok(self.take(1)?[0])
    }

    fn le(&mut self, n: u64) -> Res<u64> {
        Ok(self.take(n)?.iter().rev().fold(0, |v, b| v << 8 | u64::from(*b)))
    }

    /// The leading ones of the first byte say how many bytes follow; the rest of its bits are the highest.
    fn number(&mut self) -> Res<u64> {
        let first = self.byte()?;
        let more = first.leading_ones();
        let low = self.le(more.into())?;
        let high = if more < 7 { u64::from(first) & (0x7f >> more) } else { 0 };
        Ok(low | high << (8 * more % 64))
    }

    /// How many of something there are, each of which takes at least a bit of the header.
    fn count(&mut self) -> Res<usize> {
        let n = self.number()?;
        if n > self.0.len() as u64 * 8 { Err("the header counts more than it can hold") } else { Ok(n as usize) }
    }

    fn bits(&mut self, n: usize) -> Res<Vec<bool>> {
        let b = self.take(n.div_ceil(8) as u64)?;
        Ok((0..n).map(|i| b[i / 8] >> (7 - i % 8) & 1 == 1).collect())
    }

    /// Which of them have a value.
    fn defined(&mut self, n: usize) -> Res<Vec<bool>> {
        if self.byte()? != 0 { Ok(alloc::vec![true; n]) } else { self.bits(n) }
    }

    fn crcs(&mut self, n: usize) -> Res<Vec<Option<u32>>> {
        self.defined(n)?.into_iter().map(|d| if d { self.le(4).map(|v| Some(v as u32)) } else { Ok(None) }).collect()
    }

    fn folder(&mut self) -> Res<Folder> {
        let mut coders = Vec::new();
        let (mut inputs, mut outputs) = (0, 0);
        for _ in 0..self.count()? {
            let flags = self.byte()?;
            if flags & 0x80 != 0 {
                return Err("a coder has more than one method");
            }
            let method = self.take((flags & 15).into())?.to_vec();
            let (i, o) = if flags & 0x10 != 0 { (self.count()?, self.count()?) } else { (1, 1) };
            let props = if flags & 0x20 != 0 {
                let n = self.number()?;
                self.take(n)?.to_vec()
            } else {
                Vec::new()
            };
            (inputs, outputs) = (inputs + i, outputs + o);
            coders.push(Coder { method, props, inputs: i, outputs: o });
        }
        let small = |n: u64| usize::try_from(n).map_err(|_| CUT);
        let mut pairs = Vec::new();
        for _ in 1..outputs {
            pairs.push((small(self.number()?)?, small(self.number()?)?));
        }
        let n = (inputs + 1).checked_sub(outputs.max(1)).ok_or("a folder has more outputs than inputs")?;
        let mut packed = Vec::new();
        if n == 1 {
            packed.extend((0..inputs).find(|i| pairs.iter().all(|(p, _)| p != i)));
        } else {
            for _ in 0..n {
                packed.push(small(self.number()?)?);
            }
        }
        if packed.len() != n {
            return Err("a folder reads nothing");
        }
        Ok(Folder { coders, pairs, packed, sizes: alloc::vec![0; outputs], crc: None, pack: None, streams: Vec::new() })
    }

    fn streams(&mut self) -> Res<Vec<Folder>> {
        let mut folders: Vec<Folder> = Vec::new();
        let (mut at, mut packs) = (0, Vec::new());
        let mut counted = false;
        loop {
            match self.byte()? {
                END => break,
                PACK => {
                    at = self.number()?;
                    let n = self.count()?;
                    loop {
                        match self.byte()? {
                            END => break,
                            SIZE => packs = (0..n).map(|_| self.number()).collect::<Res<_>>()?,
                            CRC => drop(self.crcs(n)?),
                            _ => return Err("the header has something unknown about packed streams"),
                        }
                    }
                }
                UNPACK => {
                    if self.byte()? != FOLDER {
                        return Err("the header has no folders where they should be");
                    }
                    let n = self.count()?;
                    if self.byte()? != 0 {
                        return Err("the folders are stored elsewhere");
                    }
                    folders = (0..n).map(|_| self.folder()).collect::<Res<_>>()?;
                    loop {
                        match self.byte()? {
                            END => break,
                            UNPACK_SIZE => {
                                for size in folders.iter_mut().flat_map(|f| &mut f.sizes) {
                                    *size = self.number()?;
                                }
                            }
                            CRC => {
                                let crcs = self.crcs(n)?;
                                folders.iter_mut().zip(crcs).for_each(|(f, c)| f.crc = c);
                            }
                            _ => return Err("the header has something unknown about folders"),
                        }
                    }
                }
                SUBSTREAMS => {
                    counted = true;
                    self.substreams(&mut folders)?;
                }
                _ => return Err("the header has something unknown about streams"),
            }
        }
        let mut packs = packs.into_iter();
        for f in &mut folders {
            if !counted {
                f.streams.push((f.size().ok_or("a folder has no output, or several")?, f.crc));
            }
            for i in 0..f.packed.len() {
                let n = packs.next().ok_or("the folders need more packed streams than there are")?;
                f.pack = Some((at, n)).filter(|_| i == 0 && f.packed.len() == 1);
                at = at.checked_add(n).ok_or("the packed streams are too long")?;
            }
        }
        Ok(folders)
    }

    fn substreams(&mut self, folders: &mut [Folder]) -> Res<()> {
        let mut counts = alloc::vec![1; folders.len()];
        let mut what = self.byte()?;
        if what == COUNTS {
            for c in &mut counts {
                *c = self.number()?;
            }
            what = self.byte()?;
        }
        for (f, n) in folders.iter_mut().zip(&counts) {
            f.streams.clear();
            if *n == 0 {
                continue;
            }
            // All but the last have their length here.
            let mut left = f.size().ok_or("a folder has no output, or several")?;
            if *n > 1 && what != SIZE {
                return Err("the files of a folder have no length");
            }
            for _ in 1..*n {
                let size = self.number()?;
                left = left.checked_sub(size).ok_or("the files of a folder are longer than it")?;
                f.streams.push((size, None));
            }
            f.streams.push((left, None));
        }
        if what == SIZE {
            what = self.byte()?;
        }
        // The crc32 of the only file of a folder is that of the folder.
        let own = |f: &Folder| f.streams.len() == 1 && f.crc.is_some();
        for f in folders.iter_mut().filter(|f| own(f)) {
            f.streams[0].1 = f.crc;
        }
        while what != END {
            if what != CRC {
                return Err("the header has something unknown about the files of a folder");
            }
            let n = folders.iter().filter(|f| !own(f)).map(|f| f.streams.len()).sum();
            let mut crcs = self.crcs(n)?.into_iter();
            for s in folders.iter_mut().filter(|f| !own(f)).flat_map(|f| &mut f.streams) {
                s.1 = crcs.next().flatten();
            }
            what = self.byte()?;
        }
        Ok(())
    }

    fn files(&mut self) -> Res<Vec<File>> {
        let n = self.count()?;
        let mut files: Vec<File> = (0..n).map(|_| File::default()).collect();
        loop {
            let what = self.byte()?;
            if what == END {
                return Ok(files);
            }
            let size = self.number()?;
            let mut r = Reader(self.take(size)?);
            match what {
                EMPTY_STREAM => {
                    let bits = r.bits(n)?;
                    files.iter_mut().zip(bits).for_each(|(f, b)| f.empty_stream = b);
                }
                EMPTY_FILE | ANTI => {
                    let bits = r.bits(files.iter().filter(|f| f.empty_stream).count())?;
                    for (f, b) in files.iter_mut().filter(|f| f.empty_stream).zip(bits) {
                        *(if what == ANTI { &mut f.anti } else { &mut f.empty_file }) = b;
                    }
                }
                NAMES => {
                    if r.byte()? != 0 {
                        return Err("the names are stored elsewhere");
                    }
                    let mut units = r.0.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]]));
                    for f in &mut files {
                        let name = units.by_ref().take_while(|u| *u != 0);
                        f.name = char::decode_utf16(name).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect::<String>().into_bytes();
                    }
                }
                MTIME | ATTRIBUTES => {
                    let defined = r.defined(n)?;
                    if r.byte()? != 0 {
                        return Err("the times are stored elsewhere");
                    }
                    for (f, _) in files.iter_mut().zip(defined).filter(|(_, d)| *d) {
                        if what == MTIME {
                            f.mtime = Some(r.le(8)?);
                        } else {
                            f.attributes = Some(r.le(4)? as u32);
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

/// The folder that holds the real header.
pub fn encoded(b: &[u8]) -> Res<Folder> {
    let mut r = Reader(b);
    r.byte()?;
    let mut folders = r.streams()?;
    if folders.len() == 1 { Ok(folders.remove(0)) } else { Err("the header is not in one folder") }
}

pub fn parse(b: &[u8]) -> Res<Header> {
    let mut r = Reader(b);
    if r.byte()? != HEADER {
        return Err("it does not begin like a header");
    }
    let mut out = Header::default();
    loop {
        match r.byte()? {
            END => {
                let streams = out.folders.iter().enumerate().flat_map(|(i, f)| {
                    let mut at = 0;
                    f.streams.iter().map(move |s| {
                        at += s.0;
                        (i, at - s.0, *s)
                    })
                });
                out.files.iter_mut().filter(|f| !f.empty_stream).zip(streams).for_each(|(f, s)| f.place = Some(s));
                return Ok(out);
            }
            ARCHIVE => {
                while r.byte()? != END {
                    let n = r.number()?;
                    r.take(n)?;
                }
            }
            MORE_STREAMS => drop(r.streams()?),
            STREAMS => out.folders = r.streams()?,
            FILES => out.files = r.files()?,
            _ => return Err("the header has something unknown"),
        }
    }
}
