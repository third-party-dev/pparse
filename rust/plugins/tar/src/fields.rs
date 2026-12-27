//! Which bytes of its headers an entry was read from (spec/fields.md).

use super::*;
use pparse_sdk::msg::fields::{LONGEST_NAME, raw};
use pparse_sdk::fields::{Record, window, within};

/// How far before an entry's header its extended headers are looked for.
const BEFORE: u64 = 64 << 10;

pub fn fields<'a>(asked: &'a Asked<'a>, input: &'a Input<'a>) -> Fields<'a> {
    let (1, "entry", Some(header)) = (asked.depth, asked.kind, asked.int("header_offset")) else { return Fields::Unknown };
    let span = input.span;
    if within(span, header, BLOCK).is_none_or(|r| r.length < BLOCK) {
        return Fields::Unknown;
    }
    let from = header - BEFORE.min((header - span.offset) / BLOCK * BLOCK);
    let Some((range, data)) = window(input, 1) else {
        return Fields::read(Range { source: span.source, offset: from, length: header + BLOCK - from }, vec![]);
    };
    if range.offset != from || data.len() as u64 != header + BLOCK - from || !checksum_ok(&data[data.len() - BLOCK as usize..]) {
        return Fields::Unknown;
    }
    let (before, h) = data.split_at(data.len() - BLOCK as usize);
    let at = |i: usize| Range { source: span.source, offset: from + i as u64, length: 0 };
    let mut r = Record::new(asked, at(0), before);
    // The extended headers end where the entry's own begins, so they are found from the last one to the first.
    let mut chain = Vec::new();
    let mut end = before.len();
    while let Some(start) = extended(&before[..end]) {
        chain.push(start);
        end = start;
    }
    for start in chain.into_iter().rev() {
        let size = octal(&before[start + 124..start + 136]).unwrap_or(0) as usize;
        let data = start + BLOCK as usize;
        r.plain(match before[start + 156] { b'L' => "header of a long name", b'K' => "header of a long link", b'g' => "header of global pax records", _ => "header of pax records" }, start, BLOCK as usize);
        match before[start + 156] {
            b'L' => r.raw("name", "name", data, cstr(&before[data..data + size]).len()),
            b'K' => r.raw("linkname", "linkname", data, cstr(&before[data..data + size]).len()),
            _ => records(&mut r, data, size),
        }
    }
    let mut r = r.go_on(at(before.len()), h);
    let ustar = &h[257..263] == b"ustar\0";
    let gnu = &h[257..265] == b"ustar  \0";
    let name = cstr(&h[..100]);
    let prefix = if ustar { cstr(&h[345..500]) } else { &[] };
    // The name is one or two pieces of this header, or it came from an extended one.
    let own = asked.raw("name").is_some_and(|n| if prefix.is_empty() { n == name } else { n.strip_prefix(prefix).and_then(|n| n.strip_prefix(b"/")) == Some(name) });
    r.put("name", 0, 100, asked.path("name").filter(|_| own));
    for (key, from, len) in [("mode", 100, 8), ("uid", 108, 8), ("gid", 116, 8), ("size", 124, 12), ("mtime", 136, 12)] {
        r.put(key, from, len, asked.same(key, octal(&h[from..from + len]).unwrap_or(0)));
    }
    r.plain("checksum", 148, 8);
    r.put("typeflag", 156, 1, asked.path("typeflag"));
    let text = |r: &mut Record<'_, 'a>, key: &'static str, from: usize, len: usize| {
        let path = asked.same_raw(key, cstr(&h[from..from + len]));
        r.put(key, from, len, path);
    };
    text(&mut r, "linkname", 157, 100);
    if ustar || gnu {
        r.put("magic", 257, 8, asked.path("format").filter(|_| !r.out.iter().any(|f| f.name.ends_with("pax records"))));
        text(&mut r, "uname", 265, 32);
        text(&mut r, "gname", 297, 32);
        r.plain("devmajor", 329, 8);
        r.plain("devminor", 337, 8);
    }
    if ustar {
        r.put("name prefix", 345, 155, asked.path("name").filter(|_| own && !prefix.is_empty()));
    }
    Fields::Are(r.out)
}

/// Where the extended header starts that ends with these bytes.
fn extended(b: &[u8]) -> Option<usize> {
    let block = BLOCK as usize;
    (2..=b.len() / block).map(|n| b.len() - n * block).find(|&at| {
        let h = &b[at..at + block];
        let size = octal(&h[124..136]).unwrap_or(0);
        matches!(h[156], b'x' | b'g' | b'L' | b'K') && checksum_ok(h) && size > 0 && round_up(size) == (b.len() - at - block) as u64
    })
}

/// The pax records in `size` bytes at `from`.
fn records<'a>(r: &mut Record<'_, 'a>, from: usize, size: usize) {
    let mut i = from;
    let end = from + size;
    while i < end {
        let d = &r.data[i..end];
        let Some(sp) = d.iter().position(|b| *b == b' ') else { return };
        let Some(len) = core::str::from_utf8(&d[..sp]).ok().and_then(|s| s.parse::<usize>().ok()) else { return };
        if len < sp + 3 || len > d.len() {
            return;
        }
        let rec = &d[sp + 1..len - 1];
        let Some(eq) = rec.iter().position(|b| *b == b'=') else { return };
        let (key, value) = (&rec[..eq], &rec[eq + 1..]);
        let at = i + sp + 1 + eq + 1;
        // What it is called in the entry's value, and the record itself under `pax`.
        let own = match key {
            b"path" => "name",
            b"linkpath" => "linkname",
            b"size" => "size",
            b"uname" => "uname",
            b"gname" => "gname",
            _ => "",
        };
        let number = core::str::from_utf8(value).ok().and_then(|s| s.parse::<u64>().ok());
        let path = r.asked.same_raw(own, value).or_else(|| r.asked.same(own, number?));
        if path.is_some() {
            r.put(own, at, value.len(), path);
        }
        if let Some(Value::Map(all)) = r.asked.get("pax") {
            let hit = all.iter().find(|(k, v)| raw(k) == Some(key) && raw(v) == Some(value));
            if let Some((Value::Text(k), _)) = hit {
                let k: &'a str = k;
                r.put(if k.len() > LONGEST_NAME || k.is_empty() { "pax record" } else { k }, at, value.len(), Some(vec![Value::Text("pax"), Value::Text(k)]));
            }
        }
        i += len;
    }
}
