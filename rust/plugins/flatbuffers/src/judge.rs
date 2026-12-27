//! Is a hit a buffer of this schema (spec/hunting.md, "judge")? From the root, tables are followed as the schema has them: each field has to be inside its
//! table, and what it leads to inside the space, with a length that fits. A buffer without an identifier has only this, so nothing may be wrong in it. Where
//! a buffer ends is written nowhere.

use alloc::vec;
use alloc::vec::Vec;
use pparse_bfbs::{BaseType, Schema};
use pparse_sdk::Judged;
use pparse_sdk::look::{Look, Seen, no};
use pparse_sdk::msg::{Input, Range};

use crate::{FKind, TOSA_HEAD, i32_at, plan_fields, tosa_major, u16_at, u32_at, u64_at};

const FIRST: u64 = 2048;
/// Tables that are looked at, and how deep.
const TABLES: usize = 24;
const DEEP: u32 = 5;
/// What is read together, since every step asks for all again.
const MOST: u64 = 24 << 10;
/// Steps with reads; one more has to answer.
const READS: u64 = 7;
/// The most that is left free before the first thing in a buffer, as it is aligned.
const ALIGN: usize = 64;
/// Things that have to be right in a buffer without an identifier.
const LEAST: u64 = 6;
/// Of a text, only so much is looked at.
const TEXT: u64 = 64;

enum Miss {
    /// Not read yet.
    Need,
    /// Behind the space.
    Cut,
    Bad,
}

struct Bytes<'a> {
    from: u64,
    to: u64,
    parts: Vec<(u64, &'a [u8])>,
    want: Vec<(u64, u64)>,
}

impl<'a> Bytes<'a> {
    fn get(&mut self, at: u64, length: u64) -> Result<&'a [u8], Miss> {
        if at < self.from {
            return Err(Miss::Bad);
        }
        let end = at.checked_add(length).filter(|e| *e <= self.to).ok_or(Miss::Cut)?;
        match self.parts.iter().find(|(from, d)| *from <= at && end <= from + d.len() as u64) {
            Some((from, d)) => Ok(&d[(at - from) as usize..(end - from) as usize]),
            None => {
                self.want.push((at, length));
                Err(Miss::Need)
            }
        }
    }

    /// The length at `at`, of `head` bytes, of things of `size` bytes, that have to be there.
    fn count(&mut self, at: u64, head: u64, size: u64) -> Result<u64, Miss> {
        let b = self.get(at, head)?;
        let n = if head == 8 { u64_at(b, 0) } else { u32_at(b, 0).map(u64::from) }.unwrap_or(0);
        let end = n.checked_mul(size).and_then(|n| n.checked_add(at + head)).ok_or(Miss::Bad)?;
        if end > self.to { Err(Miss::Cut) } else { Ok(n) }
    }

    fn text(&mut self, at: u64) -> Result<(), Miss> {
        let n = self.count(at, 4, 1)?;
        let b = self.get(at + 4, n.min(TEXT) + u64::from(n <= TEXT))?;
        let (b, end) = if n <= TEXT { b.split_at(n as usize) } else { (b, &[0][..]) };
        // A character can be cut.
        let right = match core::str::from_utf8(b) {
            Ok(_) => true,
            Err(e) => n > TEXT && e.error_len().is_none(),
        };
        if right && end == [0] { Ok(()) } else { Err(Miss::Bad) }
    }
}

struct Walk<'s, 'a> {
    schema: &'s Schema<'s>,
    bytes: Bytes<'a>,
    /// (object of the schema, place, depth)
    tables: Vec<(usize, u64, u32)>,
    /// Things that a field led to and that are right.
    right: u64,
    /// The root has a list of tables, and something is in it.
    list: bool,
    /// The buffer has an identifier, so it may be newer than the schema.
    named: bool,
}

impl Walk<'_, '_> {
    /// One table; what it leads to is added.
    fn table(&mut self, (obj, pos, depth): (usize, u64, u32)) -> Result<(), Miss> {
        let schema = self.schema;
        let object = schema.object(obj).map_err(|_| Miss::Bad)?;
        let back = i32_at(self.bytes.get(pos, 4)?, 0).unwrap_or(0);
        let vt = pos.checked_add_signed(-i64::from(back)).filter(|_| back != 0).ok_or(Miss::Bad)?;
        let head = self.bytes.get(vt, 4)?;
        let (size, length) = (u16_at(head, 0).unwrap_or(0), u16_at(head, 2).unwrap_or(0));
        let known = 4 + 2 * object.field_count().map_err(|_| Miss::Bad)?;
        if size < 4 || size % 2 != 0 || length < 4 || (!self.named && usize::from(size) > known) {
            return Err(Miss::Bad);
        }
        let (vtb, tbl) = (self.bytes.get(vt, size.into()), self.bytes.get(pos, length.into()));
        let (vtb, tbl) = (vtb?, tbl?);
        let mut result = Ok(());
        for f in plan_fields(schema, &object, pos, tbl, vtb).map_err(|_| Miss::Bad)? {
            match self.field(f.kind, tbl, depth) {
                Ok(()) => {}
                // The others can be read together with this one.
                Err(Miss::Need) => result = Err(Miss::Need),
                Err(m) => return Err(m),
            }
        }
        result
    }

    fn field(&mut self, kind: FKind, tbl: &[u8], depth: u32) -> Result<(), Miss> {
        let tables = &mut self.tables;
        let mut follow = |obj: usize, at: u64| {
            if depth < DEEP && tables.len() < TABLES {
                tables.push((obj, at, depth + 1));
            }
        };
        match kind {
            FKind::Scalar { bt: BaseType::Bool, rel } if tbl.get(rel).is_none_or(|b| *b > 1) => return Err(Miss::Bad),
            FKind::Scalar { .. } | FKind::Struct { .. } => return Ok(()),
            FKind::Str { target } => self.bytes.text(target)?,
            FKind::VecScalar { elem, target, head } => {
                self.bytes.count(target, head, elem.scalar_size().unwrap_or(1).into())?;
            }
            FKind::VecThunk { elem, obj, target, types: 0 } => {
                let object = usize::try_from(obj).ok().and_then(|i| self.schema.object(i).ok().map(|o| (i, o)));
                let inline = object.as_ref().filter(|(_, o)| o.is_struct().unwrap_or(false)).map(|(_, o)| o.bytesize().unwrap_or(1).max(1) as u64);
                let n = self.bytes.count(target, 4, inline.unwrap_or(4))?;
                if n > 0 && inline.is_none() {
                    let first = target + 4;
                    let at = first + u64::from(u32_at(self.bytes.get(first, 4)?, 0).unwrap_or(0));
                    match object {
                        Some((i, _)) if elem == BaseType::Obj => {
                            self.bytes.get(at, 4)?;
                            follow(i, at);
                            self.list |= depth == 0;
                        }
                        _ if elem == BaseType::String => self.bytes.text(at)?,
                        _ => {}
                    }
                }
            }
            FKind::VecThunk { target, .. } => {
                self.bytes.count(target, 4, 4)?;
            }
            FKind::Table { obj, target } => {
                self.bytes.get(target, 4)?;
                follow(obj, target);
            }
            // Something that the schema or this parser does not know is no mistake in the buffer.
            FKind::Bad(m) => return if m.contains("outside") { Err(Miss::Bad) } else { Ok(()) },
        }
        self.right += 1;
        Ok(())
    }
}

/// A buffer is written from its end to its start, and the root table comes last: so it or its table of fields is the first thing in it, behind zeros for the
/// alignment. A field in the middle of a buffer that leads to a table looks like the start of one, and has other fields behind it.
fn first(head: &[u8], root: usize) -> bool {
    let vt = i32_at(head, root).and_then(|back| root.checked_add_signed(-(back as isize)));
    vt.map(|vt| vt.min(root)).filter(|at| (4..4 + ALIGN).contains(at)).and_then(|at| head.get(4..at)).is_some_and(|b| b.iter().all(|b| *b == 0))
}

pub fn judge(schema: &Schema, start: u64, input: &Input) -> Judged {
    let look = Look::new(input);
    let step = input.windows.iter().map(|w| w.request >> 32).max().unwrap_or(0);
    let mut parts: Vec<(u64, &[u8])> = look.all().collect();
    if parts.is_empty() {
        let range = Range { source: input.span.source, offset: start, length: FIRST.max(TOSA_HEAD).min(look.to - start.min(look.to)) };
        return Judged::Read(vec![(1 << 32, range)]);
    }
    parts.sort_by_key(|p| p.0);
    let head = parts[0].1;
    let ident = schema.file_ident().ok().flatten().filter(|i| !i.is_empty());
    if ident.is_some_and(|i| head.get(4..8) != Some(i.as_bytes())) {
        return no();
    }
    if ident == Some("TOSA") {
        // Two versions have the same identifier, and numbers that differ.
        let old = !matches!(schema.object_by_name("tosa.ArgMaxAttribute"), Ok(Some(_)));
        if tosa_major(head).map_or(old, |major| (major == 0) != old) {
            return no();
        }
    }
    let root = schema.root_table().ok().flatten().and_then(|r| schema.object_by_name(r.name().ok()?).ok().flatten());
    let (Some((root, _)), Some(at)) = (root, u32_at(head, 0).filter(|r| *r >= 4)) else { return no() };
    if ident.is_none() && !first(head, at as usize) {
        return no();
    }
    let old: Vec<(u64, u64)> = input.windows.iter().map(|w| (w.range.offset, w.range.length)).collect();
    let bytes = Bytes { from: start, to: look.to, parts, want: Vec::new() };
    let mut w = Walk { schema, bytes, tables: vec![(root, start.saturating_add(at.into()), 0)], right: 0, list: false, named: ident.is_some() };
    let (mut n, mut word) = (0, None);
    while let Some(t) = w.tables.get(n).copied() {
        match w.table(t) {
            Ok(()) | Err(Miss::Need) => {}
            // One without a name is nothing if anything is wrong with it.
            Err(_) if ident.is_none() => return no(),
            Err(Miss::Bad) if n == 0 => return no(),
            Err(Miss::Bad) => word = Some("damaged"),
            Err(Miss::Cut) => word = word.or(Some("cut")),
        }
        n += 1;
    }
    let want = core::mem::take(&mut w.bytes.want);
    let all: u64 = old.iter().chain(&want).map(|r| r.1).sum();
    if !want.is_empty() && step < READS && all <= MOST {
        let new = want.into_iter().map(|(offset, length)| (offset, length, step + 1));
        let kept = input.windows.iter().map(|w| (w.request, w.range));
        let reads = new.enumerate().map(|(i, (offset, length, step))| (step << 32 | i as u64, Range { source: input.span.source, offset, length }));
        return Judged::Read(kept.chain(reads).collect());
    }
    if w.right == 0 || ident.is_none() && (w.right < LEAST || !w.list) {
        return no();
    }
    let mut evidence = vec![if ident.is_some() { "identifier" } else { "tables" }];
    if ident.is_some() {
        evidence.push("tables");
    }
    evidence.extend(word);
    evidence.push("no-end");
    let checked = FIRST.min(look.to - start).min(8);
    look.is(Seen { start, end: None, exact: false, checked, evidence, variant: None })
}
