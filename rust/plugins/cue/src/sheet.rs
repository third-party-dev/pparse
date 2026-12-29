//! The commands of a sheet, one in each line.

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::disk::{Fields, Item, Layout, Say, Table};
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::walk::{File, Stop, bad, unsupported};

/// A sheet is a page of text.
const LONGEST: u64 = 1 << 20;
const TRACKS: usize = 1024;

const LONG: &str = "it is too long for a cue sheet";
const NO_TRACK: &str = "there is no track in it";
const LINE: &str = "a line that is no command of a cue sheet";
const ORDER: &str = "the track begins before the one in front of it";
const NO_START: &str = "nothing says where the track begins";
const TYPE: &str = "a type of track that is not known";

/// Words of a line: text in quotation marks is one, and may have spaces in it.
fn words(line: &[u8]) -> Vec<&[u8]> {
    let (mut b, mut out) = (line, Vec::new());
    loop {
        b = b.trim_ascii_start();
        let Some(first) = b.first() else { return out };
        let (from, end) = if *first == b'"' { (1, b[1..].iter().position(|c| *c == b'"').map_or(b.len(), |i| i + 1)) } else { (0, b.iter().position(u8::is_ascii_whitespace).unwrap_or(b.len())) };
        out.push(&b[from..end]);
        b = b.get(end + from..).unwrap_or(&[]);
    }
}

fn number(b: &[u8]) -> Option<u64> {
    (!b.is_empty() && b.len() < 6).then(|| b.iter().try_fold(0, |n, c| c.is_ascii_digit().then(|| n * 10 + u64::from(c - b'0')))).flatten()
}

/// `minutes:seconds:sectors`, as a number of sectors.
fn time(b: &[u8]) -> Option<u64> {
    let p = b.split(|c| *c == b':').map(number).collect::<Option<Vec<_>>>()?;
    let [m, s, f] = p[..] else { return None };
    (s < 60 && f < 75).then_some((m * 60 + s) * 75 + f)
}

/// What a type is, and how large its sectors are.
fn kind(word: &[u8]) -> Option<(&'static str, &'static str, u64)> {
    Some(match &word.to_ascii_uppercase()[..] {
        b"AUDIO" => ("audio", "", 2352),
        b"CDG" => ("audio", "", 2448),
        b"MODE1/2048" => ("data", "mode1", 2048),
        b"MODE1/2352" => ("data", "mode1", 2352),
        b"MODE2/2048" => ("data", "mode2-xa", 2048),
        b"MODE2/2324" => ("data", "mode2-xa", 2324),
        b"MODE2/2336" | b"CDI/2336" => ("data", "mode2", 2336),
        b"MODE2/2352" | b"CDI/2352" => ("data", "mode2", 2352),
        _ => return None,
    })
}

#[derive(Default)]
struct Track<'a> {
    index: u64,
    kind: Option<(&'static str, &'static str, u64)>,
    /// The number of its file, that file's name, and whether its bytes are sectors.
    file: usize,
    name: &'a [u8],
    raw: bool,
    /// Sectors from the start of the file: where the track begins, and where the silence before it does.
    start: Option<u64>,
    gap: Option<u64>,
    text: Fields,
}

pub struct Cue;

impl Table for Cue {
    fn read(f: &File) -> Result<Layout, Stop> {
        if f.end() > LONGEST {
            return unsupported(LONG);
        }
        let all = f.up_to(0, f.end())?;
        let mut l = Layout::default();
        let mut tracks: Vec<Track> = Vec::new();
        let (mut file, mut files, mut wrong) = ((&b""[..], false), 0, false);
        for line in all.strip_prefix(b"\xef\xbb\xbf").unwrap_or(all).split(|c| matches!(c, b'\n' | b'\r')) {
            let w = words(line);
            let Some(command) = w.first() else { continue };
            let arg = |i: usize| w.get(i).copied().unwrap_or(&[]);
            let last = tracks.last_mut().filter(|t| t.file == files);
            let key = match &command.to_ascii_uppercase()[..] {
                b"FILE" if w.len() >= 2 => {
                    // MOTOROLA is music with the bytes of each number in the other order. Other types have a head, or are compressed.
                    file = (arg(1), w.len() < 3 || [&b"BINARY"[..], b"MOTOROLA"].iter().any(|t| arg(2).eq_ignore_ascii_case(t)));
                    files += 1;
                    continue;
                }
                b"TRACK" => {
                    let Some(index) = number(arg(1)).filter(|_| files > 0 && tracks.len() < TRACKS) else {
                        wrong = true;
                        continue;
                    };
                    tracks.push(Track { index, kind: kind(arg(2)), file: files, name: file.0, raw: file.1, ..Track::default() });
                    continue;
                }
                b"INDEX" => {
                    match (last, number(arg(1)), time(arg(2))) {
                        (Some(t), Some(0), Some(n)) => t.gap = Some(n),
                        (Some(t), Some(1), Some(n)) => t.start = Some(n),
                        (Some(_), Some(_), Some(_)) => {}
                        _ => wrong = true,
                    }
                    continue;
                }
                b"TITLE" => "title",
                b"PERFORMER" => "performer",
                b"SONGWRITER" => "songwriter",
                b"ISRC" => "isrc",
                b"CATALOG" => "catalog",
                b"REM" | b"PREGAP" | b"POSTGAP" | b"FLAGS" | b"CDTEXTFILE" => continue,
                _ => {
                    wrong = true;
                    continue;
                }
            };
            let to = match tracks.last_mut() {
                Some(t) => &mut t.text,
                None => &mut l.root,
            };
            if !to.iter().any(|(k, _)| *k == key) {
                to.push((key, Say::Text(arg(1).to_vec())));
            }
        }
        if tracks.is_empty() {
            return bad(NO_TRACK);
        }
        l.root.extend([("tracks", Say::Int(tracks.len() as u64)), ("files", Say::Int(files as u64))]);
        if wrong {
            l.errors.push((ErrorCode::Malformed, LINE));
        }
        l.items.push(Item::area("table", (0, f.end())));
        // Tracks of one file can have sectors of different sizes, so each place depends on those before it.
        let (mut before, mut place) = ((0, 0, 0), Some(0));
        for (i, t) in tracks.iter().enumerate() {
            let (kind, mode, size) = t.kind.unwrap_or(("other", "", 0));
            let mut value = vec![("name", Say::Text(alloc::format!("{:02}", t.index).into_bytes())), ("index", Say::Int(t.index)), ("type", Say::Word(kind))];
            if !mode.is_empty() {
                value.push(("mode", Say::Word(mode)));
            }
            value.push(("file", Say::Text(t.name.to_vec())));
            let mut fault = t.kind.is_none().then_some(TYPE).or(t.start.is_none().then_some(NO_START));
            let mut to_byte = |sector: u64| {
                if t.file != before.0 {
                    (before, place) = ((t.file, 0, size), Some(0));
                }
                place = place.zip(sector.checked_sub(before.1)).and_then(|(p, n)| n.checked_mul(before.2)?.checked_add(p));
                before = (t.file, sector, size);
                place
            };
            if let Some(gap) = t.gap {
                to_byte(gap);
            }
            if let (Some(start), true) = (t.start, size > 0) {
                value.extend([("sector_size", Say::Int(size)), ("first", Say::Int(start))]);
                let at = to_byte(start);
                let next = tracks.get(i + 1).filter(|n| n.file == t.file).map(|n| n.gap.or(n.start));
                if at.is_none() {
                    fault = fault.or(Some(ORDER));
                }
                if let Some(at) = at.filter(|_| t.raw) {
                    value.push(("offset", Say::Int(at)));
                    if let Some(sectors) = next.flatten().and_then(|n| n.checked_sub(start)) {
                        value.push(("length", Say::Int(sectors * size)));
                    }
                }
            }
            value.extend(t.text.iter().cloned());
            let mut item = Item::part(value, None);
            if let Some(m) = fault {
                item.error(ErrorCode::Malformed, m);
            }
            l.items.push(item);
        }
        Ok(l)
    }
}

/// Is it a cue sheet, as far as its beginning shows? `whole`: this is all of it.
pub fn is(b: &[u8], whole: bool) -> Option<bool> {
    let mut lines = b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(b).split(|c| matches!(c, b'\n' | b'\r')).map(words).filter(|w| !w.is_empty()).collect::<Vec<_>>();
    if !whole {
        lines.pop();
    }
    let mut file = false;
    for w in &lines {
        match &w[0].to_ascii_uppercase()[..] {
            b"FILE" => file = true,
            b"TRACK" if file && w.len() >= 3 && number(w[1]).is_some() => return Some(true),
            b"REM" | b"CATALOG" | b"CDTEXTFILE" | b"TITLE" | b"PERFORMER" | b"SONGWRITER" => {}
            _ => return Some(false),
        }
    }
    if whole { Some(false) } else { None }
}
