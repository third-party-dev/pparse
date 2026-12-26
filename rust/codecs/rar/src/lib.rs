//! What RAR packs files with: version 5, and version 3 (RAR 2.9 to 4). One stream is a run: the packed data of one file, or of a
//! chain of solid files, one after the other. Written from the RAR 5.0 technical note and libarchive's reader, not from UnRAR.
//!
//! The matches refer to the text before the filters are undone, so the decoder has a window of its own.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod bits;
mod filters;
mod rar3;
mod rar5;

use alloc::vec::Vec;
use pparse_codec::{Decoder, Error, Fault, MAX_WINDOW, Next, Out, Progress, Reader, malformed, put, put_bytes, truncated};

/// Output of one call, about.
const CHUNK: u64 = 1 << 18;

/// How a step ended: input used, or how much is needed to go on.
enum Step {
    Used(usize),
    Need(usize),
}

/// A part of the output that is changed before it is given out.
#[derive(Clone)]
struct Filter {
    start: u64,
    length: u64,
    /// What to do, and how.
    kind: u64,
    args: [u32; 2],
}

/// The text before the filters, from `base` on; `emit` is how far it was given out.
#[derive(Clone, Default)]
struct Text {
    buf: Vec<u8>,
    base: u64,
    emit: u64,
    keep: usize,
    filters: Vec<Filter>,
    /// Where the current file begins and ends.
    start: u64,
    end: u64,
}

impl Text {
    fn written(&self) -> u64 {
        self.base + self.buf.len() as u64
    }

    fn slice(&self, from: u64, to: u64) -> &[u8] {
        &self.buf[(from - self.base) as usize..(to - self.base) as usize]
    }

    fn copy(&mut self, distance: usize, length: usize) -> Result<(), Error> {
        let from = match self.buf.len().checked_sub(distance) {
            Some(from) if distance > 0 => from,
            _ => return Err(malformed("a match reaches before the window")),
        };
        let end = self.buf.len() + length;
        while self.buf.len() < end {
            let n = (self.buf.len() - from).min(end - self.buf.len());
            self.buf.extend_from_within(from..from + n);
        }
        Ok(())
    }

    /// Give out what no filter waits for; all of it if `last`.
    fn flush(&mut self, out: &mut Out, last: bool, undo: fn(&Filter, &mut Vec<u8>, u32) -> Result<(), Error>) -> Result<(), Error> {
        let written = self.written();
        let mut used = 0;
        while let Some(f) = self.filters.get(used) {
            if self.emit < f.start {
                let to = written.min(f.start);
                out.extend(self.slice(self.emit, to));
                self.emit = to;
                if to < f.start {
                    break;
                }
            }
            let end = f.start + f.length;
            if written < end {
                break;
            }
            let mut data = self.slice(f.start, end).to_vec();
            let at = (f.start - self.start) as u32;
            undo(f, &mut data, at)?;
            used += 1;
            // More than one filter of the same part.
            while let Some(g) = self.filters.get(used).filter(|g| (g.start, g.length) == (f.start, f.length)) {
                undo(g, &mut data, at)?;
                used += 1;
            }
            out.extend(&data);
            self.emit = end;
        }
        self.filters.drain(..used);
        if self.filters.is_empty() || last {
            out.extend(self.slice(self.emit, written));
            self.emit = written;
        }
        let spare = self.buf.len().saturating_sub(self.keep + (written - self.emit) as usize);
        if spare > (self.keep / 4).max(4 << 20) {
            self.buf.drain(..spare);
            self.base += spare as u64;
        }
        Ok(())
    }
}

/// What is common to both versions.
#[derive(Clone)]
struct Run {
    /// Packed and unpacked size.
    files: Vec<(u64, u64)>,
    index: usize,
    /// Packed bytes of the current file that were not used.
    pack: u64,
    /// The rest of them is not needed.
    skip: bool,
    /// Bits used of the next byte.
    bit: usize,
    text: Text,
}

impl Run {
    fn finished(&self) -> bool {
        self.index >= self.files.len()
    }

    /// Set up the current file.
    fn begin(&mut self) {
        let (pack, size) = self.files.get(self.index).copied().unwrap_or_default();
        (self.pack, self.skip, self.bit) = (pack, false, 0);
        self.text.start = self.text.written();
        self.text.end = self.text.start.saturating_add(size);
    }

    /// Input was read up to this bit.
    fn used(&mut self, at: usize) -> Step {
        self.bit = at % 8;
        Step::Used(at / 8)
    }

    /// Whether the text ends where the file does.
    fn check(&self) -> Result<(), Error> {
        if self.text.written() > self.text.end { Err(malformed("the file is longer than it says")) } else { Ok(()) }
    }
}

#[derive(Clone)]
enum Version {
    Five(rar5::State),
    Three(rar3::State),
}

#[derive(Clone)]
pub struct Rar {
    run: Run,
    version: Version,
}

impl Rar {
    /// `files` is the packed and unpacked size of each, `dictionary` how far back a match can reach.
    pub fn new(version: u32, files: Vec<(u64, u64)>, dictionary: u64) -> Result<Rar, Error> {
        let (version, least) = match version {
            5 => (Version::Five(rar5::State::default()), 1),
            3 => (Version::Three(rar3::State::default()), rar3::REACH),
            _ => return Err((Fault::Unsupported, "the version of the packing is not known")),
        };
        let total = files.iter().try_fold(0u64, |n, f| n.checked_add(f.1).filter(|n| *n < 1 << 62));
        let keep = dictionary.max(least).min(total.ok_or(malformed("the files are too long"))?);
        if keep > MAX_WINDOW as u64 {
            return Err((Fault::Limit, "the dictionary is larger than is allowed"));
        }
        let text = Text { keep: keep as usize, ..Text::default() };
        let mut run = Run { files, index: 0, pack: 0, skip: false, bit: 0, text };
        run.begin();
        Ok(Rar { run, version })
    }

    fn flush(&mut self, out: &mut Out, end_of_file: bool) -> Result<(), Error> {
        match self.version {
            Version::Five(_) => self.run.text.flush(out, end_of_file, filters::undo5),
            Version::Three(_) => self.run.text.flush(out, end_of_file && self.run.index + 1 >= self.run.files.len(), filters::undo3),
        }
    }

    fn step(&mut self, data: &[u8], out: &mut Out) -> Result<Step, Error> {
        let run = &mut self.run;
        if run.skip {
            if run.pack > 0 {
                return Ok(if data.is_empty() { Step::Need(1) } else { Step::Used(data.len()) });
            }
            self.flush(out, true)?;
            let run = &mut self.run;
            run.index += 1;
            run.begin();
            match &mut self.version {
                Version::Five(s) => {
                    run.text.filters.clear();
                    s.next_file();
                }
                Version::Three(s) => s.next_file(),
            }
            return Ok(Step::Used(0));
        }
        let step = match &mut self.version {
            Version::Five(s) => s.step(run, data),
            Version::Three(s) => s.step(run, data),
        };
        // What came before an error is good.
        let flushed = self.flush(out, false);
        let step = step?;
        flushed.map(|()| step)
    }
}

impl Decoder for Rar {
    fn decode(&mut self, data: &[u8], last: bool, out: &mut Out) -> Progress {
        let (mut pos, begin) = (0, self.run.text.written());
        while !self.run.finished() {
            if self.run.text.written() - begin >= CHUNK {
                return Ok((pos, Next::Again));
            }
            let d = &data[pos..];
            let d = &d[..usize::try_from(self.run.pack).map_or(d.len(), |n| n.min(d.len()))];
            match self.step(d, out)? {
                Step::Used(n) => {
                    pos += n;
                    self.run.pack -= n as u64;
                }
                Step::Need(_) if last => return Err(truncated("the data ends inside a file")),
                Step::Need(n) => return Ok((pos, Next::More(n))),
            }
        }
        Ok((pos, Next::Done))
    }

    fn save(&self, w: &mut Vec<u8>) {
        let (r, t) = (&self.run, &self.run.text);
        for n in [r.index as u64, r.pack, r.skip.into(), r.bit as u64, t.base, t.emit, t.start, t.end, t.filters.len() as u64] {
            put(w, n);
        }
        for f in &t.filters {
            for n in [f.start, f.length, f.kind, f.args[0].into(), f.args[1].into()] {
                put(w, n);
            }
        }
        put_bytes(w, &t.buf);
        match &self.version {
            Version::Five(s) => s.save(w),
            Version::Three(s) => s.save(w),
        }
    }

    fn load(&mut self, r: &mut Reader) -> Option<()> {
        let run = &mut self.run;
        (run.index, run.pack, run.skip, run.bit) = (r.size()?, r.u64()?, r.u64()? == 1, r.size()?);
        let t = &mut run.text;
        (t.base, t.emit, t.start, t.end) = (r.u64()?, r.u64()?, r.u64()?, r.u64()?);
        t.filters.clear();
        for _ in 0..r.size()? {
            t.filters.push(Filter { start: r.u64()?, length: r.u64()?, kind: r.u64()?, args: [r.u64()? as u32, r.u64()? as u32] });
        }
        t.buf = r.bytes()?.to_vec();
        match &mut self.version {
            Version::Five(s) => s.load(r),
            Version::Three(s) => s.load(r),
        }
    }
}
