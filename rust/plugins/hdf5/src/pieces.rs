//! What the elements of a virtual dataset are, in their order: runs of elements of other datasets, and of the fill value.

use crate::dataset::{Mapping, Selection};
use crate::file::*;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;

/// The most runs that are put together.
pub const MAX_RUNS: usize = 1 << 16;

const MANY: E = E::Bad(pparse_sdk::msg::ErrorCode::Unsupported, "the parts of a virtual dataset are in too many pieces");

/// Elements of a selection that follow each other: the first one, and how many.
struct Run {
    at: Vec<u64>,
    count: u64,
}

/// Where a run of elements comes from: a mapping, and an element of its dataset (one number: its place in the order of all).
pub struct Piece {
    pub mapping: usize,
    pub at: Vec<u64>,
}

/// The next one behind another in the last dimension.
fn follows(a: &Run, b: &[u64]) -> bool {
    match (a.at.split_last(), b.split_last()) {
        (Some((x, head)), Some((y, other))) => head == other && x.checked_add(a.count) == Some(*y),
        _ => false,
    }
}

/// The runs of a selection in the order in which its elements are taken, `most` elements at most. `dims` are those of the dataset, if
/// they are known: nothing is taken beyond them, and the runs begin at places in the order of all elements, so that they go on over rows.
fn runs(s: &Selection, dims: Option<&[u64]>, most: u64) -> Res<Vec<Run>> {
    let mut out: Vec<Run> = Vec::new();
    let mut taken = 0u64;
    // False when there is enough.
    let mut push = |at: &[u64], count: u64, dims: Option<&[u64]>| -> Res<bool> {
        let count = count.min(most - taken);
        let all = dims.map(|d| [at.iter().zip(d).fold(0u64, |n, (x, d)| n.saturating_mul(*d).saturating_add(*x))]);
        let at = all.as_ref().map_or(at, |a| &a[..]);
        if count > 0 {
            taken += count;
            let full = out.len() >= MAX_RUNS;
            match out.last_mut() {
                Some(l) if follows(l, at) => l.count += count,
                _ if full => return Err(MANY),
                _ => out.push(Run { at: at.to_vec(), count }),
            }
        }
        Ok(taken < most)
    };
    let fits = |rank: usize| if dims.is_none_or(|d| d.len() == rank) { Ok(()) } else { bad("a selection does not have the rank of its dataset") };
    match s {
        Selection::None => {}
        Selection::All => {
            push(&[0], most, None)?;
        }
        Selection::Points(points) => {
            for p in points {
                fits(p.len())?;
                if dims.is_some_and(|d| p.iter().zip(d).any(|(x, d)| x >= d)) {
                    return bad("a selection reaches past the end of its dataset");
                }
                if !push(p, 1, dims)? {
                    break;
                }
            }
        }
        // The blocks have no elements in common, but their rows are taken in turns.
        Selection::Blocks(blocks) => {
            for (first, last) in blocks {
                fits(first.len())?;
                if first.iter().zip(last).any(|(a, b)| a > b) || dims.is_some_and(|d| last.iter().zip(d).any(|(x, d)| x >= d)) {
                    return bad("a selection reaches past the end of its dataset");
                }
            }
            let (mut blocks, mut dims) = (blocks.clone(), dims.map(<[u64]>::to_vec));
            // Whole rows are elements of a dataset with one dimension less.
            while let Some(&[.., up, d]) = dims.as_deref() {
                if d == 0 || !blocks.iter().all(|(a, z)| a.last() == Some(&0) && z.last() == Some(&(d - 1))) {
                    break;
                }
                for (a, z) in &mut blocks {
                    (a.pop(), z.pop());
                    a.iter_mut().last().into_iter().for_each(|x| *x *= d);
                    z.iter_mut().last().into_iter().for_each(|x| *x = *x * d + d - 1);
                }
                let mut less = dims.take().unwrap_or_default();
                less.truncate(less.len() - 2);
                less.push(up * d);
                dims = Some(less);
            }
            let mut rows: Vec<Run> = Vec::new();
            for (first, last) in &blocks {
                let Some(end) = first.len().checked_sub(1) else { continue };
                let mut at = first.clone();
                loop {
                    if rows.len() >= MAX_RUNS {
                        return Err(MANY);
                    }
                    rows.push(Run { at: at.clone(), count: (last[end] - first[end]).saturating_add(1) });
                    let Some(k) = (0..end).rev().find(|k| at[*k] < last[*k]) else { break };
                    at[k] += 1;
                    at[k + 1..end].copy_from_slice(&first[k + 1..end]);
                }
            }
            rows.sort_by(|a, b| a.at.cmp(&b.at));
            for r in rows {
                if !push(&r.at, r.count, dims.as_deref())? {
                    break;
                }
            }
        }
        Selection::Regular(sides) => {
            fits(sides.len())?;
            // For each dimension: start, stride, count, block. Without an end it goes on to that of the dataset.
            let mut all = Vec::new();
            for (k, [start, stride, count, block]) in sides.iter().enumerate() {
                let (Some(start), Some(stride)) = (*start, *stride) else { return bad("a selection has no beginning") };
                let dim = dims.map(|d| d[k]);
                if dim.is_none() && k > 0 && (count.is_none() || block.is_none()) {
                    return Err(E::Bad(pparse_sdk::msg::ErrorCode::Unsupported, "a part of a virtual dataset has no end in a dimension that is not the first"));
                }
                let open = dim.unwrap_or(u64::MAX).saturating_sub(start);
                let block = block.unwrap_or(open);
                let count = count.unwrap_or(if stride == 0 { 1 } else { open.div_ceil(stride) });
                if count > 1 && stride < block {
                    return bad("the blocks of a selection overlap");
                }
                // Blocks without a gap are one.
                let (count, block) = if stride == block { (count.min(1), count.saturating_mul(block)) } else { (count, block) };
                all.push((start, stride, count, block, dim.unwrap_or(u64::MAX)));
            }
            let mut dims = dims.map(<[u64]>::to_vec);
            // Whole rows are elements of a dataset with one dimension less.
            while let (Some(less), &[.., up, (0, _, 1, block, d)]) = (&mut dims, &all[..]) {
                if block < d || d == 0 {
                    break;
                }
                all.truncate(all.len() - 2);
                all.push((up.0 * d, up.1.saturating_mul(d), up.2, up.3.saturating_mul(d), up.4 * d));
                less.truncate(all.len() - 1);
                less.push(up.4 * d);
            }
            let Some((&(start, stride, count, block, dim), outer)) = all.split_last() else { return Ok(out) };
            if start >= dim || all.iter().any(|s| s.2 == 0 || s.3 == 0) {
                return Ok(out);
            }
            // Which block, and which row of it, in each of the outer dimensions.
            let mut place: Vec<(u64, u64)> = outer.iter().map(|_| (0, 0)).collect();
            let coordinate = |(s, (i, j)): (&(u64, u64, u64, u64, u64), &(u64, u64))| i.checked_mul(s.1).and_then(|x| x.checked_add(s.0)?.checked_add(*j)).filter(|x| *x < s.4);
            'rows: loop {
                if let Some(mut at) = outer.iter().zip(&place).map(coordinate).collect::<Option<Vec<u64>>>() {
                    at.push(0);
                    for i in 0..count {
                        let Some(x) = i.checked_mul(stride).and_then(|x| x.checked_add(start)).filter(|x| *x < dim) else { break };
                        at[outer.len()] = x;
                        if !push(&at, block.min(dim - x), dims.as_deref())? {
                            break 'rows;
                        }
                    }
                }
                for k in (0..place.len()).rev() {
                    let (i, j) = place[k];
                    let next = if j + 1 < outer[k].3 { (i, j + 1) } else { (i + 1, 0) };
                    if next.0 < outer[k].2 && coordinate((&outer[k], &next)).is_some() {
                        place[k] = next;
                        continue 'rows;
                    }
                    place[k] = (0, 0);
                }
                break;
            }
        }
    }
    Ok(out)
}

/// The runs of a virtual dataset in the order of its elements, with how many each has; without a piece it is the fill value.
/// Where parts have the same elements the last one counts, as when HDF5 reads them one after the other.
pub fn pieces(mappings: &[Mapping], dims: &[u64]) -> Res<Vec<(u64, Option<Piece>)>> {
    let mut total = 1u64;
    for d in dims {
        total = total.checked_mul(*d).ok_or(E::Bad(pparse_sdk::msg::ErrorCode::Malformed, "the shape is too large"))?;
    }
    // By the first element: how many, and what of which mapping.
    let mut found: BTreeMap<u64, (u64, usize, Vec<u64>)> = BTreeMap::new();
    let mut count = 0usize;
    for (number, m) in mappings.iter().enumerate() {
        if let Selection::Regular(sides) = &m.selection {
            let numbered = |name: &[u8]| name.windows(2).any(|w| w == b"%b");
            if sides.iter().any(|s| s[2].is_none()) && (numbered(&m.file) || numbered(&m.dataset)) {
                return Err(E::Bad(pparse_sdk::msg::ErrorCode::Unsupported, "a virtual dataset whose sources have numbers in their names (%b) is not put together"));
            }
        }
        // Points may be there more than once.
        let own = runs(&m.selection, Some(dims), if matches!(m.selection, Selection::All) { total } else { u64::MAX })?;
        let wanted = own.iter().map(|r| r.count).sum::<u64>();
        let theirs = runs(&m.source, None, wanted)?;
        let mut theirs = theirs.into_iter();
        let mut now = theirs.next();
        for r in own {
            let mut start = r.at.first().copied().unwrap_or(0);
            let mut left = r.count;
            while left > 0 {
                let Some(from) = &mut now else { break };
                let n = left.min(from.count);
                count += 1;
                if count > MAX_RUNS {
                    return Err(MANY);
                }
                insert(&mut found, start, n, number, from.at.clone());
                (start, left, from.count) = (start + n, left - n, from.count - n);
                if let Some(last) = from.at.last_mut() {
                    *last = last.saturating_add(n);
                }
                if from.count == 0 {
                    now = theirs.next();
                }
            }
        }
    }
    let mut out = Vec::new();
    let mut at = 0;
    for (start, (n, mapping, from)) in found {
        if start > at {
            out.push((start - at, None));
        }
        at = start + n;
        out.push((n, Some(Piece { mapping, at: from })));
    }
    if at < total {
        out.push((total - at, None));
    }
    Ok(out)
}

/// Put a run where others may be: what they have of its elements is not theirs any more.
fn insert(found: &mut BTreeMap<u64, (u64, usize, Vec<u64>)>, start: u64, n: u64, mapping: usize, at: Vec<u64>) {
    let end = start + n;
    let behind = |at: &[u64], by: u64| {
        let mut at = at.to_vec();
        if let Some(l) = at.last_mut() {
            *l = l.saturating_add(by);
        }
        at
    };
    if let Some((&s, o)) = found.range_mut(..start).next_back() {
        let stop = s + o.0;
        if stop > start {
            o.0 = start - s;
            if stop > end {
                let rest = (stop - end, o.1, behind(&o.2, end - s));
                found.insert(end, rest);
            }
        }
    }
    while let Some((&s, _)) = found.range(start..end).next() {
        let Some(o) = found.remove(&s) else { break };
        if s + o.0 > end {
            found.insert(end, (s + o.0 - end, o.1, behind(&o.2, end - s)));
        }
    }
    found.insert(start, (n, mapping, at));
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    /// The elements of a selection one by one, by its definition.
    fn slow(s: &Selection, dims: &[u64]) -> Vec<u64> {
        let total: u64 = dims.iter().product();
        let place = |mut n: u64| {
            let mut at = vec![0; dims.len()];
            for k in (0..dims.len()).rev() {
                (at[k], n) = (n % dims[k], n / dims[k]);
            }
            at
        };
        match s {
            Selection::All => (0..total).collect(),
            Selection::None => vec![],
            Selection::Points(p) => p.iter().map(|p| p.iter().zip(dims).fold(0, |n, (x, d)| n * d + x)).collect(),
            Selection::Blocks(b) => (0..total).filter(|n| b.iter().any(|(a, z)| place(*n).iter().zip(a.iter().zip(z)).all(|(x, (a, z))| a <= x && x <= z))).collect(),
            Selection::Regular(r) => {
                let inside = |(x, s): (u64, &[Option<u64>; 4])| {
                    let (start, stride) = (s[0].unwrap(), s[1].unwrap());
                    x >= start && (x - start) / stride < s[2].unwrap_or(u64::MAX) && (x - start) % stride < s[3].unwrap_or(u64::MAX)
                };
                (0..total).filter(|n| place(*n).into_iter().zip(r).all(inside)).collect()
            }
        }
    }

    #[test]
    fn selections_and_what_they_make() {
        let mut seed = 5u64;
        let mut rnd = |n: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        for _ in 0..4000 {
            let dims: Vec<u64> = (0..1 + rnd(4)).map(|_| 1 + rnd(5)).collect();
            let total: u64 = dims.iter().product();
            let mut selection = |dims: &[u64]| match rnd(6) {
                0 => Selection::All,
                1 => Selection::Points((0..rnd(5)).map(|_| dims.iter().map(|d| rnd(*d)).collect()).collect()),
                2 => {
                    // Blocks that share no element: cut one dimension.
                    let (k, mut blocks) = (rnd(dims.len() as u64) as usize, vec![]);
                    let cut = rnd(dims[k]);
                    for part in [(0, cut), (cut, dims[k])] {
                        let side = |i: usize, d: u64, rnd: &mut dyn FnMut(u64) -> u64| {
                            let (from, to) = if i == k { part } else { (0, d) };
                            let a = from + if rnd(2) == 0 { 0 } else { rnd(to - from) };
                            (a, if rnd(2) == 0 { to - 1 } else { a + rnd(to - a) })
                        };
                        if part.0 < part.1 {
                            blocks.push(dims.iter().enumerate().map(|(i, d)| side(i, *d, &mut rnd)).unzip());
                        }
                    }
                    blocks.reverse();
                    Selection::Blocks(blocks)
                }
                _ => Selection::Regular(
                    dims.iter()
                        .map(|d| {
                            let block = 1 + rnd(3);
                            let start = if rnd(2) == 0 { 0 } else { rnd(*d) };
                            [Some(start), Some(block + rnd(3)), if rnd(3) == 0 { None } else { Some(rnd(6)) }, Some(block)]
                        })
                        .collect(),
                ),
            };
            let own: Vec<Selection> = (0..1 + rnd2(total)).map(|_| selection(&dims)).collect();
            let mut want = vec![None; total as usize];
            let mut list = vec![];
            for (i, s) in own.into_iter().enumerate() {
                let to = slow(&s, &dims);
                let ours: Vec<u64> = runs(&s, Some(&dims), if matches!(s, Selection::All) { total } else { u64::MAX }).unwrap().iter().flat_map(|r| r.at[0]..r.at[0] + r.count).collect();
                assert_eq!(ours, to);
                // From every second element of a line, from the third on.
                let source = Selection::Regular(vec![[Some(2), Some(2), None, Some(1)]]);
                to.iter().enumerate().for_each(|(k, x)| want[*x as usize] = Some((i, 2 + 2 * k as u64)));
                list.push(Mapping { file: vec![], dataset: vec![], source, selection: s });
            }
            let mut got = vec![];
            for (n, p) in pieces(&list, &dims).unwrap() {
                got.extend((0..n).map(|k| p.as_ref().map(|p| (p.mapping, p.at[0] + k))));
            }
            assert_eq!(got, want);
        }
    }

    fn rnd2(n: u64) -> u64 {
        n % 3
    }

    /// Of a file with many pictures, each a dataset of its own: a piece for each.
    #[test]
    fn whole_rows_are_one_piece() {
        let one = |i| Mapping { file: vec![], dataset: vec![], source: Selection::All, selection: Selection::Regular([[i, 1, 1, 1], [0, 1, 1, 1 << 20], [0, 1, 1, 1 << 20]].map(|s| s.map(Some)).to_vec()) };
        let list: Vec<Mapping> = (0..100).map(one).collect();
        assert_eq!(pieces(&list, &[100, 1 << 20, 1 << 20]).unwrap().len(), 100);
        let rows = Mapping { source: Selection::Blocks(vec![(vec![0, 0], vec![1 << 20, 4])]), ..one(0) };
        assert!(pieces(&[rows], &[1, 1 << 20, 1 << 20]).is_err());
    }
}
