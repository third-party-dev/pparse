//! Filters that make data easier to compress, undone: differences of bytes, and the targets of branches in machine code.

use alloc::vec::Vec;
use pparse_codec::{Decoder, Next, Out, Progress, Reader, put, put_bytes};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    X86,
    PowerPc,
    Ia64,
    Arm,
    ArmThumb,
    Sparc,
    Arm64,
    RiscV,
}

const ARCHS: [Arch; 8] = [Arch::X86, Arch::PowerPc, Arch::Ia64, Arch::Arm, Arch::ArmThumb, Arch::Sparc, Arch::Arm64, Arch::RiscV];

#[derive(Clone)]
enum Kind {
    /// Each byte is stored as the difference to the one so far back.
    Delta { distance: u8, before: Vec<u8>, at: u8 },
    /// `at` is the address of the next byte; `mask` is what x86 has to know of the bytes before.
    Branch { arch: Arch, at: u32, mask: u32 },
}

#[derive(Clone)]
pub struct Filter {
    kind: Kind,
    /// Bytes that cannot be decided without the ones that follow.
    held: Vec<u8>,
}

impl Filter {
    /// `distance` is 1 less than it is.
    pub fn delta(distance: u8) -> Filter {
        Filter { kind: Kind::Delta { distance, before: alloc::vec![0; 256], at: 0 }, held: Vec::new() }
    }

    pub fn branch(arch: Arch, start: u32) -> Filter {
        Filter { kind: Kind::Branch { arch, at: start, mask: 0 }, held: Vec::new() }
    }

    /// As xz numbers them. `props` is what a file says about it.
    pub fn numbered(id: u64, props: &[u8]) -> Option<Filter> {
        if id == 3 {
            return if let [d] = props { Some(Filter::delta(*d)) } else { None };
        }
        let arch = *ARCHS.get(usize::try_from(id.checked_sub(4)?).ok()?)?;
        match props {
            [] => Some(Filter::branch(arch, 0)),
            [a, b, c, d] => {
                let start = u32::from_le_bytes([*a, *b, *c, *d]);
                let step = match arch {
                    Arch::X86 => 1,
                    Arch::Ia64 => 16,
                    Arch::ArmThumb | Arch::RiscV => 2,
                    _ => 4,
                };
                (start % step == 0).then(|| Filter::branch(arch, start))
            }
            _ => None,
        }
    }

    /// More data. What can be told so far is given back; with `end` that is everything.
    pub fn push(&mut self, data: &[u8], end: bool) -> Vec<u8> {
        self.held.extend_from_slice(data);
        let n = match &mut self.kind {
            Kind::Delta { distance, before, at } => {
                for b in &mut self.held {
                    *b = b.wrapping_add(before[at.wrapping_sub(*distance).wrapping_sub(1) as usize]);
                    before[*at as usize] = *b;
                    *at = at.wrapping_add(1);
                }
                self.held.len()
            }
            Kind::Branch { arch, at, mask } => {
                let n = arch.undo(&mut self.held, *at, mask);
                *at = at.wrapping_add(n as u32);
                n
            }
        };
        let rest = if end { Vec::new() } else { self.held.split_off(n) };
        core::mem::replace(&mut self.held, rest)
    }

    pub fn save(&self, w: &mut Vec<u8>) {
        let (n, a, b, before): (u8, u32, u32, &[u8]) = match &self.kind {
            Kind::Delta { distance, before, at } => (0, (*distance).into(), (*at).into(), before),
            Kind::Branch { arch, at, mask } => (*arch as u8 + 1, *at, *mask, &[]),
        };
        w.push(n);
        put(w, a.into());
        put(w, b.into());
        put_bytes(w, before);
        put_bytes(w, &self.held);
    }

    pub fn read(r: &mut Reader) -> Option<Filter> {
        let (n, a, b) = (usize::from(r.u8()?), r.u64()? as u32, r.u64()? as u32);
        let before = r.bytes()?.to_vec();
        let held = r.bytes()?.to_vec();
        let kind = match n.checked_sub(1) {
            None if before.len() == 256 => Kind::Delta { distance: a as u8, before, at: b as u8 },
            None => return None,
            Some(n) => Kind::Branch { arch: *ARCHS.get(n)?, at: a, mask: b },
        };
        Some(Filter { kind, held })
    }
}

impl Decoder for Filter {
    fn decode(&mut self, data: &[u8], last: bool, out: &mut Out) -> Progress {
        out.extend(&self.push(data, last));
        Ok((data.len(), if last { Next::Done } else { Next::More(1) }))
    }
    fn boundary(&self) -> bool {
        true
    }
    fn save(&self, w: &mut Vec<u8>) {
        Filter::save(self, w);
    }
    fn load(&mut self, r: &mut Reader) -> Option<()> {
        *self = Filter::read(r)?;
        Some(())
    }
}

fn le32(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

fn put32(b: &mut [u8], i: usize, v: u32) {
    b[i..i + 4].copy_from_slice(&v.to_le_bytes());
}

impl Arch {
    /// Make the targets relative again in as many bytes as can be decided, and say how many. The first is at `at`.
    fn undo(self, b: &mut [u8], at: u32, mask: &mut u32) -> usize {
        let here = |i: usize| at.wrapping_add(i as u32);
        let mut i = 0;
        match self {
            Arch::X86 => return x86(b, at, mask),
            Arch::RiscV => return riscv(b, at),
            Arch::Arm => {
                while i + 4 <= b.len() {
                    if b[i + 3] == 0xeb {
                        let to = (le32(b, i) << 8 >> 6).wrapping_sub(here(i).wrapping_add(8)) >> 2;
                        put32(b, i, to & 0xff_ffff | 0xeb00_0000);
                    }
                    i += 4;
                }
            }
            Arch::ArmThumb => {
                while i + 4 <= b.len() {
                    if b[i + 1] & 0xf8 == 0xf0 && b[i + 3] & 0xf8 == 0xf8 {
                        let v = le32(b, i);
                        let to = (v & 0x7ff) << 11 | v >> 16 & 0x7ff;
                        let to = (to << 1).wrapping_sub(here(i).wrapping_add(4)) >> 1;
                        put32(b, i, 0xf800_f000 | to >> 11 & 0x7ff | (to & 0x7ff) << 16);
                        i += 2;
                    }
                    i += 2;
                }
            }
            Arch::PowerPc => {
                while i + 4 <= b.len() {
                    let v = le32(b, i).swap_bytes();
                    if v & 0xfc00_0003 == 0x4800_0001 {
                        put32(b, i, (v.wrapping_sub(here(i)) & 0x3ff_fffc | 0x4800_0001).swap_bytes());
                    }
                    i += 4;
                }
            }
            Arch::Sparc => {
                while i + 4 <= b.len() {
                    let v = le32(b, i).swap_bytes();
                    if v >> 22 == 0x100 || v >> 22 == 0x1ff {
                        let v = (v << 2).wrapping_sub(here(i)) >> 2;
                        put32(b, i, (0x4000_0000u32.wrapping_sub(v & 0x40_0000) | 0x4000_0000 | v & 0x3f_ffff).swap_bytes());
                    }
                    i += 4;
                }
            }
            Arch::Arm64 => {
                while i + 4 <= b.len() {
                    let v = le32(b, i);
                    if v >> 26 == 0x25 {
                        put32(b, i, 0x9400_0000 | v.wrapping_sub(here(i) >> 2) & 0x3ff_ffff);
                    } else if v & 0x9f00_0000 == 0x9000_0000 {
                        let to = v >> 29 & 3 | v >> 3 & 0x1f_fffc;
                        if to.wrapping_add(0x2_0000) & 0x1c_0000 == 0 {
                            let to = to.wrapping_sub(here(i) >> 12);
                            put32(b, i, v & 0x9000_001f | (to & 3) << 29 | (to & 0x3_fffc) << 3 | 0u32.wrapping_sub(to & 0x2_0000) & 0xe0_0000);
                        }
                    }
                    i += 4;
                }
            }
            Arch::Ia64 => {
                // Which of the three instructions of a bundle are branches, by its template.
                const SLOTS: [u8; 32] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 4, 6, 6, 0, 0, 7, 7, 4, 4, 0, 0, 4, 4, 0, 0];
                while i + 16 <= b.len() {
                    let slots = SLOTS[usize::from(b[i] & 31)];
                    for slot in (0..3).filter(|s| slots >> s & 1 == 1) {
                        let bit = 5 + slot * 41;
                        let from = i + bit / 8;
                        let all = (0..6).fold(0u64, |v, k| v | u64::from(b[from + k]) << (8 * k));
                        let v = all >> (bit % 8);
                        if v >> 37 & 15 == 5 && v >> 9 & 7 == 0 {
                            let to = (v >> 13 & 0xf_ffff | (v >> 36 & 1) << 20) as u32;
                            let to = u64::from((to << 4).wrapping_sub(here(i)) >> 4);
                            let v = v & !(0x8f_ffff << 13) | (to & 0xf_ffff) << 13 | (to & 0x10_0000) << 16;
                            let all = all & ((1 << (bit % 8)) - 1) | v << (bit % 8);
                            (0..6).for_each(|k| b[from + k] = (all >> (8 * k)) as u8);
                        }
                    }
                    i += 16;
                }
            }
        }
        i
    }
}

fn x86(b: &mut [u8], at: u32, state: &mut u32) -> usize {
    // How many bytes back an opcode was seen that was not converted, by the mask.
    const BACK: [u32; 8] = [0, 1, 2, 2, 3, 3, 3, 3];
    let sign = |b: u8| b == 0 || b == 0xff;
    let Some(end) = b.len().checked_sub(4).filter(|n| *n > 0) else { return 0 };
    let mut mask = *state;
    // The last opcode; one before the data at first.
    let mut seen = -1isize;
    let mut i = 0;
    while i < end {
        if b[i] & 0xfe != 0xe8 {
            i += 1;
            continue;
        }
        let gap = i as isize - seen;
        seen = i as isize;
        mask = if gap > 3 { 0 } else { mask << (gap - 1) & 7 };
        if mask != 0 && (!matches!(mask, 1 | 2 | 4) || sign(b[i + 4 - BACK[mask as usize] as usize])) {
            mask = mask << 1 | 1;
            i += 1;
            continue;
        }
        if !sign(b[i + 4]) {
            mask = mask << 1 | 1;
            i += 1;
            continue;
        }
        let mut from = le32(b, i + 1);
        let to = loop {
            let to = from.wrapping_sub(at.wrapping_add(i as u32).wrapping_add(5));
            if mask == 0 {
                break to;
            }
            let bits = BACK[mask as usize] * 8;
            if !sign((to >> (24 - bits)) as u8) {
                break to;
            }
            from = to ^ ((1 << (32 - bits)) - 1);
        };
        let to = to & 0x1ff_ffff;
        put32(b, i + 1, to | 0u32.wrapping_sub(to & 0x100_0000));
        i += 5;
    }
    let gap = i as isize - seen;
    *state = if gap > 3 { 0 } else { mask << (gap - 1) };
    i
}

fn riscv(b: &mut [u8], at: u32) -> usize {
    let mut i = 0;
    while i + 8 <= b.len() {
        let here = at.wrapping_add(i as u32);
        if b[i] == 0xef && b[i + 1] & 0x0d == 0 {
            let [b1, b2, b3] = [b[i + 1], b[i + 2], b[i + 3]].map(u32::from);
            let to = ((b1 & 0xf0) << 13 | b2 << 9 | b3 << 1).wrapping_sub(here);
            b[i + 1] = (b1 & 0x0f | to >> 8 & 0xf0) as u8;
            b[i + 2] = (to >> 16 & 0x0f | to >> 7 & 0x10 | to << 4 & 0xe0) as u8;
            b[i + 3] = (to >> 4 & 0x7f | to >> 13 & 0x80) as u8;
            i += 4;
        } else if b[i] & 0x7f == 0x17 {
            let (one, two) = (le32(b, i), le32(b, i + 4));
            let (one, two) = if one & 0xe80 != 0 {
                if (one << 8 ^ two.wrapping_sub(3)) & 0xf_8003 != 0 {
                    i += 6;
                    continue;
                }
                let to = (one & 0xffff_f000).wrapping_add(two >> 20);
                (0x17 | 2 << 7 | two << 12, to)
            } else {
                let register = one >> 27;
                if one.wrapping_sub(0x3117) << 18 >= register & 0x1d {
                    i += 4;
                    continue;
                }
                let to = two.swap_bytes().wrapping_sub(here);
                (0x17 | register << 7 | to.wrapping_add(0x800) & 0xffff_f000, one >> 12 | to << 20)
            };
            put32(b, i, one);
            put32(b, i + 4, two);
            i += 8;
        } else {
            i += 2;
        }
    }
    i
}
