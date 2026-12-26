//! LZMA2: chunks of LZMA or of plain bytes that say how long they are.
//!
//! So a damaged chunk is not the end: what follows it up to the next chunk that begins with an empty dictionary is lost, and how much that is is
//! known.

use crate::lzma::{Core, Props, Range, Stop};
use alloc::vec::Vec;
use pparse_codec::{Decoder, Error, MAX_WINDOW, Next, Out, Progress, Reader, malformed, put, truncated};

/// How large the dictionary is, by the byte that says it.
pub fn window(b: u8) -> Option<usize> {
    match b {
        0..40 => Some(((2 | b as usize & 1) << (b / 2 + 11)).min(MAX_WINDOW)),
        40 => Some(MAX_WINDOW),
        _ => None,
    }
}

const DAMAGED: Error = malformed("a part of the compressed data is damaged");

#[derive(Clone)]
pub struct Lzma2 {
    core: Core,
    /// A chunk must empty the dictionary, or tell the properties, before anything else.
    need_empty: bool,
    need_props: bool,
    /// The next chunk begins with an empty dictionary.
    fresh: bool,
    /// Behind a damaged chunk: how much was lost.
    lost: Option<u64>,
    done: bool,
}

impl Lzma2 {
    /// The byte that says how large the dictionary is.
    pub fn new(dictionary: u8) -> Option<Lzma2> {
        let mut core = Core::default();
        core.window = window(dictionary)?;
        Some(Lzma2 { core, need_empty: true, need_props: true, fresh: false, lost: None, done: false })
    }

    fn chunk(&mut self, r: &mut Range, out: &mut Out, n: u64, whole: bool) -> Result<(), Error> {
        match self.core.run(r, out, n, n, true)? {
            Stop::Full => {}
            Stop::Input if !whole => return Err(truncated("the data ends inside a chunk")),
            _ => return Err(malformed("a chunk is shorter than it says")),
        }
        r.normalize();
        if r.at == r.data.len() && r.code == 0 { Ok(()) } else { Err(malformed("a chunk does not end as it should")) }
    }
}

impl Decoder for Lzma2 {
    fn decode(&mut self, data: &[u8], last: bool, out: &mut Out) -> Progress {
        if self.done {
            return Ok((0, Next::Done));
        }
        out.set_window(self.core.window);
        let need = |n: usize| if last { Err(truncated("the data ends inside a chunk")) } else { Ok((0, Next::More(n))) };
        let Some(&control) = data.first() else { return need(1) };
        let empties = control == 1 || control >= 0xe0;
        if let Some(n) = self.lost
            && (empties || control == 0)
        {
            self.lost = None;
            return Ok((0, Next::Hole(n, DAMAGED)));
        }
        if control == 0 {
            self.done = true;
            return Ok((1, Next::Done));
        }
        if empties && !self.fresh {
            self.fresh = true;
            return Ok((0, Next::Again));
        }
        if control > 2 && control < 0x80 {
            return Err(malformed("there is no chunk where one should be"));
        }
        let plain = control < 0x80;
        let head = if plain { 3 } else if control >= 0xc0 { 6 } else { 5 };
        let Some(h) = data.get(..head) else { return need(head) };
        let two = |i: usize| usize::from(u16::from_be_bytes([h[i], h[i + 1]]));
        let (n, stored) = if plain { (two(1) + 1, two(1) + 1) } else { ((usize::from(control & 0x1f) << 16) + two(1) + 1, two(3) + 1) };
        let whole = data.len() >= head + stored;
        if !whole && !last {
            return need(head + stored);
        }
        if let Some(lost) = &mut self.lost {
            *lost += n as u64;
            return if whole { Ok((head + stored, Next::Again)) } else { need(0) };
        }
        self.fresh = false;
        if empties {
            (self.need_empty, self.need_props, self.core.pos) = (false, true, 0);
        } else if self.need_empty {
            return Err(malformed("the first chunk needs what was before it"));
        }
        let body = &data[head..data.len().min(head + stored)];
        if plain {
            out.extend(body);
            self.core.pos += body.len() as u64;
            return if whole { Ok((head + stored, Next::Again)) } else { need(0) };
        }
        let start = out.len();
        let mut run = || {
            if control >= 0xc0 {
                let props = Props::new(h[5]).filter(|p| p.lc + p.lp <= 4).ok_or(malformed("a chunk has properties that cannot be"))?;
                self.core.set(props);
                self.need_props = false;
            } else if self.need_props {
                return Err(malformed("a chunk has no properties"));
            } else if control >= 0xa0 {
                self.core.reset();
            }
            if !whole && body.len() < 5 {
                return Err(truncated("the data ends inside a chunk"));
            }
            let mut r = Range::begin(body).ok_or(malformed("a chunk does not begin as it should"))?;
            self.chunk(&mut r, out, n as u64, whole)
        };
        match run() {
            Ok(()) => {}
            Err(e) if !whole => return Err(e),
            Err(_) => {
                out.truncate(start);
                (self.lost, self.need_empty) = (Some(n as u64), true);
            }
        }
        Ok((head + stored, Next::Again))
    }

    fn boundary(&self) -> bool {
        self.fresh && self.lost.is_none()
    }

    fn save(&self, w: &mut Vec<u8>) {
        self.core.save(w);
        w.extend_from_slice(&[self.need_empty.into(), self.need_props.into(), self.fresh.into(), self.done.into(), self.lost.is_some().into()]);
        put(w, self.lost.unwrap_or(0));
    }

    fn load(&mut self, r: &mut Reader) -> Option<()> {
        self.core.load(r)?;
        for flag in [&mut self.need_empty, &mut self.need_props, &mut self.fresh, &mut self.done] {
            *flag = r.u8()? == 1;
        }
        let lost = r.u8()? == 1;
        self.lost = Some(r.u64()?).filter(|_| lost);
        Some(())
    }
}
