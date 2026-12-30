//! Which node has what: a tree on the chip, and what was written after it.

use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::fs::{Loader, Saver};
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::File;

use crate::node::*;

/// Levels of the tree, and nodes of it that one question reads.
const LEVELS: u64 = 64;
const VISITS: usize = 1 << 14;
/// Nodes that are remembered beside the tree.
pub const RECS: usize = 1 << 20;

/// Where a node of the tree or a file is, and the first key in it.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Branch {
    pub at: u64,
    pub length: u64,
    pub key: u64,
}

/// What a node of the tree leads to, and its level.
pub fn branches(b: &[u8], erase: u64) -> Option<(u64, Vec<Branch>)> {
    if !right(b, INDEX) {
        return None;
    }
    let (count, level) = (n16(b, 24) as usize, n16(b, 26));
    // With signatures, a hash follows each key.
    let each = (b.len() - 28).checked_div(count)?;
    if each < 20 || level >= LEVELS {
        return None;
    }
    let one = |c: &[u8]| Some(Branch { at: n32(c, 0) * erase + n32(c, 4), length: n32(c, 8), key: key_at(c, 12) }).filter(|_| n32(c, 4) < erase);
    let all = b[28..].chunks_exact(each).take(count).map(one).collect::<Option<Vec<_>>>()?;
    all.windows(2).all(|w| w[0].key <= w[1].key).then_some((level, all))
}

/// Goes through the whole tree once, so that nobody trusts it if a part of it is damaged.
#[derive(Default)]
pub struct Check {
    /// Nodes that are still to be read, with the level that they have to have, and the last key they can have.
    todo: Vec<(Branch, u64, u64)>,
    seen: u64,
}

impl Check {
    pub fn new(root: Branch) -> Check {
        Check { todo: vec![(root, u64::MAX, u64::MAX)], seen: 0 }
    }
    /// `None` as long as there is more to do.
    pub fn step(&mut self, f: &File, erase: u64) -> Result<Option<bool>, Miss> {
        // All that this turn needs is asked for at once.
        let n = self.todo.len().saturating_sub(64);
        let mut miss = false;
        for (b, ..) in &self.todo[n..] {
            miss |= b.length <= 1 << 16 && f.around(b.at, b.length) == Err(Miss::Need);
        }
        if miss {
            return Err(Miss::Need);
        }
        for (b, level, last) in self.todo.split_off(n) {
            self.seen += 1;
            if b.length > 1 << 16 || self.seen > f.end() / 48 {
                return Ok(Some(false));
            }
            let Ok(node) = f.around(b.at, b.length) else { return Ok(Some(false)) };
            let Some((own, all)) = branches(node, erase).filter(|(l, _)| level == u64::MAX || *l == level) else { return Ok(Some(false)) };
            let inside = all.iter().all(|c| (b.key..=last).contains(&c.key));
            if !inside {
                return Ok(Some(false));
            }
            if own > 0 {
                let ends = all.iter().skip(1).map(|c| c.key).chain([last]);
                self.todo.extend(all.iter().zip(ends).map(|(c, e)| (*c, own - 1, e)));
            }
        }
        Ok(self.todo.is_empty().then_some(true))
    }
    pub fn save(&self, to: &mut Saver) {
        to.ints(&self.todo.iter().flat_map(|(b, l, e)| [b.at, b.length, b.key, *l, *e]).chain([self.seen]).collect::<Vec<_>>());
    }
    pub fn load(from: &mut Loader) -> Option<Check> {
        let all = from.ints()?;
        let todo = all.chunks_exact(5).map(|c| (Branch { at: c[0], length: c[1], key: c[2] }, c[3], c[4])).collect();
        Some(Check { todo, seen: *all.last()? })
    }
}

/// What was written after the tree, or all there is if the tree is damaged.
#[derive(Default)]
pub struct Later {
    /// By key and, of a name, the name. `None` is what was taken away.
    nodes: BTreeMap<(u64, Vec<u8>), Option<(u64, u64)>>,
    /// The first block of an inode in the tree that no longer counts.
    cut: BTreeMap<u64, u64>,
    /// The end of the bytes that were written after the inode was.
    pub size: BTreeMap<u64, u64>,
}

impl Later {
    /// Take the nodes in the order in which they were written.
    pub fn apply(&mut self, mut all: Vec<Rec>) {
        all.sort_by_key(|r| r.order);
        for r in all {
            let inode = r.key >> 32;
            match r.what {
                What::Inode(names) => {
                    self.size.remove(&inode);
                    if names == 0 {
                        self.gone(inode, 0);
                        self.nodes.insert((r.key, Vec::new()), None);
                    } else {
                        self.nodes.insert((r.key, Vec::new()), Some((r.at, r.length)));
                    }
                }
                What::Data(n) => {
                    let end = (r.key & REST) * BLOCK + n;
                    let size = self.size.entry(inode).or_default();
                    *size = end.max(*size);
                    self.nodes.insert((r.key, Vec::new()), Some((r.at, r.length)));
                }
                What::Name(name, to) => {
                    self.nodes.insert((r.key, name), (to != 0).then_some((r.at, r.length)));
                }
                What::Cut(size) => {
                    self.size.insert(inode, size);
                    self.gone(inode, size.div_ceil(BLOCK).min(REST));
                }
            }
        }
    }
    fn gone(&mut self, inode: u64, block: u64) {
        let range = (key(inode, DAT, block), Vec::new())..(key(inode, DENT, 0), Vec::new());
        let keys: Vec<_> = self.nodes.range(range).map(|(k, _)| k.clone()).collect();
        for k in keys {
            self.nodes.remove(&k);
        }
        let first = self.cut.entry(inode).or_insert(block);
        *first = block.min(*first);
    }
    pub fn save(&self, to: &mut Saver) {
        to.int(self.nodes.len() as u64);
        for ((k, name), at) in &self.nodes {
            let (at, n) = at.unwrap_or((u64::MAX, 0));
            to.ints(&[*k, at, n]);
            to.bytes(name);
        }
        for m in [&self.cut, &self.size] {
            to.ints(&m.iter().flat_map(|(k, v)| [*k, *v]).collect::<Vec<_>>());
        }
    }
    pub fn load(from: &mut Loader) -> Option<Later> {
        let mut out = Later::default();
        for _ in 0..from.count(16)? {
            let [k, at, n] = from.ints()?[..] else { return None };
            out.nodes.insert((k, from.bytes()?), (at != u64::MAX).then_some((at, n)));
        }
        let mut map = || Some(from.ints()?.chunks_exact(2).map(|c| (c[0], c[1])).collect());
        (out.cut, out.size) = (map()?, map()?);
        Some(out)
    }
}

/// Where everything is.
#[derive(Default)]
pub struct Index {
    /// `None` if it is damaged.
    pub root: Option<Branch>,
    pub later: Later,
    pub erase: u64,
}

/// Places of nodes by key and name, and the key from which on there can be more.
pub type Found = (Vec<(u64, Vec<u8>, u64, u64)>, Option<u64>);

impl Index {
    /// The nodes with keys from `lo` to `hi`: `most` of them, and those that have the same key as the last one. Of names, the name comes with them.
    pub fn range(&self, f: &File, lo: u64, hi: u64, most: usize) -> Result<Found, Miss> {
        let (mut leaves, mut whole, mut miss) = (Vec::new(), true, false);
        // The next one is last.
        let mut todo: Vec<(Branch, u64)> = self.root.iter().map(|r| (*r, u64::MAX)).collect();
        let mut visits = 0;
        while let Some((b, last)) = todo.pop() {
            if leaves.len() >= most && leaves.last().is_some_and(|l: &Branch| l.key < b.key) {
                whole = false;
                break;
            }
            visits += 1;
            let node = match f.around(b.at, b.length) {
                Err(Miss::Need) => {
                    miss = true;
                    // What is behind it may be needed as well, but not much more.
                    if visits > 64 {
                        break;
                    }
                    continue;
                }
                n => n?,
            };
            let Some((level, all)) = branches(node, self.erase) else { return Err(Miss::Cut) };
            if visits > VISITS {
                return Err(Miss::Cut);
            }
            let ends: Vec<u64> = all.iter().skip(1).map(|c| c.key).chain([last]).collect();
            for (c, e) in all.iter().zip(ends).rev().filter(|(c, e)| c.key <= hi && *e >= lo) {
                if level > 0 {
                    todo.push((*c, e));
                }
            }
            if level == 0 {
                leaves.extend(all.into_iter().filter(|c| (lo..=hi).contains(&c.key)));
            }
        }
        if miss {
            return Err(Miss::Need);
        }
        let end = if whole { hi } else { leaves.last().map_or(hi, |l| l.key) };
        let mut out = Vec::new();
        for l in leaves {
            let kind = (l.key >> 29 & 7) as u8;
            let mut name = Vec::new();
            if kind == DENT || kind == XENT {
                match f.around(l.at, l.length.min(8192)) {
                    Err(Miss::Need) => {
                        miss = true;
                        continue;
                    }
                    Err(Miss::Cut) => {}
                    Ok(b) => {
                        if let Some(What::Name(n, _)) = Rec::parse(b, l.at).map(|r| r.what) {
                            name = n;
                        }
                    }
                }
            }
            let old = self.later.cut.get(&(l.key >> 32)).is_some_and(|first| kind == DAT && l.key & REST >= *first);
            if !old && !self.later.nodes.contains_key(&(l.key, name.clone())) {
                out.push((l.key, name, l.at, l.length));
            }
        }
        if miss {
            return Err(Miss::Need);
        }
        let newer = self.later.nodes.range((lo, Vec::new())..).take_while(|((k, _), _)| *k <= end);
        let (mut count, mut next) = (0, (!whole).then_some(end + 1));
        for ((k, name), at) in newer {
            if self.root.is_none() && count >= most && out.last().is_some_and(|l| l.0 < *k) {
                next = Some(*k);
                break;
            }
            if let Some((at, n)) = at {
                out.push((*k, name.clone(), *at, *n));
                count += 1;
            }
        }
        if self.root.is_some() {
            out.sort_by_key(|x| x.0);
        }
        Ok((out, next))
    }

    /// The one node with this key.
    pub fn one(&self, f: &File, key: u64) -> Result<Option<(u64, u64)>, Miss> {
        Ok(self.range(f, key, key, 1)?.0.first().map(|x| (x.2, x.3)))
    }
}
