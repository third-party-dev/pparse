//! From the first byte to the last one: which nodes there are. The size of an erase block isn't written anywhere, but some nodes are only at the beginning or at the end of one.

use pparse_sdk::fs::{Loader, Saver};

use crate::node::{Kind, Name, Order, Part, attribute, inode, name, of};

/// So many bytes that are no nodes end the file system.
const JUNK: u64 = 1 << 20;

pub enum Found {
    Block,
    Name(Name),
    Inode(u32, Part),
    /// Its number, its version, and where it is with its length.
    Attribute(u32, u32, u64, u64),
    Of(u32, u32, u32),
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Scan {
    pub order: Order,
    /// Where it goes on.
    pub at: u64,
    /// The end of the last node, and of the empty bytes behind it.
    pub end: u64,
    clean: u64,
    /// The largest number that divides the beginnings of all erase blocks that are known.
    grid: u64,
    /// Nodes, places with damaged ones, and whether there may be one behind the last node.
    pub nodes: u64,
    pub damaged: u64,
    behind: bool,
    pub over: bool,
    /// The last node is longer than what is there.
    pub cut: bool,
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

impl Scan {
    pub fn new(order: Order) -> Scan {
        Scan { order, ..Scan::default() }
    }
    /// Go through `b`, which is at `at`. What isn't whole in it is left for the next time, unless it is `last`.
    pub fn window(&mut self, b: &[u8], at: u64, last: bool, mut take: impl FnMut(Found)) {
        let mut i = 0;
        while let Some(rest) = b.get(i..).filter(|r| r.len() >= 4) {
            let word = &rest[..4];
            if word == [0xff; 4] {
                let n = rest.chunks_exact(4).take_while(|c| *c == [0xff; 4]).count() * 4;
                i += n;
                if !self.behind {
                    self.clean = at + i as u64;
                }
                continue;
            }
            if rest.len() < 12 && !last {
                break;
            }
            let Some((length, kind)) = self.order.header(rest) else {
                // Zeros fill up what is too small for a node.
                if word != [0; 4] {
                    self.behind = true;
                }
                i += 4;
                if at + i as u64 > self.end + JUNK && self.behind && at + i as u64 > self.clean + JUNK {
                    self.over = true;
                    break;
                }
                continue;
            };
            let Some(node) = rest.get(..length as usize) else {
                if last {
                    // A node that is cut.
                    self.cut = true;
                    self.found(at + i as u64, rest.len() as u64);
                    i = b.len();
                }
                break;
            };
            let here = at + i as u64;
            let o = self.order;
            let got = match kind {
                Kind::Name => name(o, node).map(Found::Name),
                Kind::Inode => inode(o, node, here).map(|(n, p)| Found::Inode(n, p)),
                Kind::Attribute => attribute(o, node).map(|(n, v)| Found::Attribute(n, v, here, length)),
                Kind::Of => of(o, node).map(|(a, b, c)| Found::Of(a, b, c)),
                Kind::Block => {
                    self.grid = gcd(self.grid, here);
                    Some(Found::Block)
                }
                Kind::Summary => {
                    self.grid = gcd(self.grid, here + length);
                    None
                }
                Kind::Other | Kind::Old => None,
            };
            let bad = got.is_none() && matches!(kind, Kind::Name | Kind::Inode | Kind::Attribute | Kind::Of);
            self.found(here, length.next_multiple_of(4));
            self.damaged += u64::from(bad);
            got.into_iter().for_each(&mut take);
            i += length.next_multiple_of(4) as usize;
        }
        self.at = at + if last { b.len() } else { i.min(b.len()) } as u64;
    }

    fn found(&mut self, at: u64, length: u64) {
        self.damaged += u64::from(core::mem::take(&mut self.behind));
        self.nodes += 1;
        self.end = at + length;
        self.clean = self.end;
    }

    /// The size of an erase block, if something says so.
    pub fn erase(&self) -> Option<u64> {
        Some(1 << self.grid.checked_ilog2()?.min(self.grid.trailing_zeros())).filter(|n| *n >= 4096)
    }

    /// Where the file system ends: with the erase block of the last node, if nothing else is in there.
    pub fn whole(&self) -> u64 {
        let end = self.erase().map_or(self.end, |n| self.end.next_multiple_of(n));
        end.min(self.clean.max(self.end))
    }

    pub fn save(&self, to: &mut Saver) {
        to.ints(&[self.order.big.into(), self.at, self.end, self.clean, self.grid, self.nodes, self.damaged, self.behind.into(), self.over.into(), self.cut.into()]);
    }
    pub fn load(from: &mut Loader) -> Option<Scan> {
        let [big, at, end, clean, grid, nodes, damaged, behind, over, cut] = from.ints()?[..] else { return None };
        Some(Scan { order: Order { big: big != 0 }, at, end, clean, grid, nodes, damaged, behind: behind != 0, over: over != 0, cut: cut != 0 })
    }
}
