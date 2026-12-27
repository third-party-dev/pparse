//! Core files and lists that are right, cut, damaged, or made to do harm. `PPARSE_FUZZ_SECONDS` lets the random damage go on for longer, with other data each time.

use pparse_msg::source::{Label, State};
use pparse_platform::memory::{Memory, Piece};
use pparse_source_dump::Dump;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const PAGE: u64 = 4096;

/// A core of 64 bits, little-endian: a note with the names of files, and segments (address, bytes in the file, bytes in memory).
fn core(files: &[(u64, u64, &[u8])], segments: &[(u64, u64, u64)]) -> Vec<u8> {
    let word = |n: u64| n.to_le_bytes();
    let mut table: Vec<u8> = [word(files.len() as u64), word(PAGE)].concat();
    files.iter().for_each(|f| table.extend([word(f.0), word(f.1), word(0)].concat()));
    files.iter().for_each(|f| table.extend([f.2, b"\0"].concat()));
    let mut note = [&5u32.to_le_bytes()[..], &(table.len() as u32).to_le_bytes(), &0x4649_4c45u32.to_le_bytes(), b"CORE\0\0\0\0"].concat();
    note.extend(&table);
    note.resize(note.len().next_multiple_of(4), 0);
    let mut out = b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0".to_vec();
    out.extend([4u16.to_le_bytes(), 62u16.to_le_bytes()].concat());
    out.extend(1u32.to_le_bytes());
    out.extend([word(0), word(64), word(0)].concat());
    out.extend(0u32.to_le_bytes());
    [64u16, 56, segments.len() as u16 + 1, 64, 0, 0].iter().for_each(|n| out.extend(n.to_le_bytes()));
    let mut at = 64 + 56 * (segments.len() as u64 + 1);
    let mut row = |kind: u32, start: u64, there: u64, length: u64| {
        out.extend([kind.to_le_bytes(), 6u32.to_le_bytes()].concat());
        out.extend([at, start, 0, there, length, 1].map(word).concat());
        at += there;
    };
    row(4, 0, note.len() as u64, 0);
    segments.iter().for_each(|s| row(1, s.0, s.1, s.2));
    out.extend(note);
    for s in segments {
        out.extend((0..s.1).map(|n| byte(s.0 + n)));
    }
    out
}

/// What is at an address.
fn byte(address: u64) -> u8 {
    (address.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32) as u8
}

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let path = std::env::temp_dir().join(format!("pparse-dump-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Folder(path)
    }

    fn open(&self, data: &[u8], list: Option<&[u8]>) -> Result<Memory, String> {
        let path = self.0.join("a core");
        std::fs::write(&path, data).unwrap();
        let beside = self.0.join("a core.regions");
        match list {
            Some(l) => std::fs::write(beside, l).unwrap(),
            None => _ = std::fs::remove_file(beside),
        }
        Memory::open(Box::<Dump>::default(), &format!("dump:{}", path.to_str().unwrap().replace(' ', "%20")), Vec::new(), None)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// All that a hunt does with a memory. The bytes that there are.
fn read_all(m: &Memory) -> u64 {
    let (mut sum, mut before) = (0, 0);
    for p in m.pieces(&[], &[]) {
        let (from, to) = match &p {
            Piece::Region { region, .. } => (region.from, region.to),
            Piece::Not { from, to, .. } => (*from, *to),
        };
        assert!(before <= from && from < to);
        before = to;
        if let Piece::Region { region, allowed } = p {
            let (copied, holes) = m.copy(region.from, region.to, allowed, None).unwrap();
            assert!(holes.is_empty(), "{holes:?}");
            sum += copied.iter().map(|c| c.to - c.from).sum::<u64>();
        }
    }
    sum
}

fn good() -> Vec<u8> {
    let low = 0x7f12_0000_0000;
    core(&[(low, low + PAGE, b"/usr/lib/a.so"), (low + 8 * PAGE, low + 9 * PAGE, b"/tmp/\xff")], &[(low, PAGE, PAGE), (low + PAGE, 100, PAGE), (low + 8 * PAGE, 0, PAGE), (0xffff_8880_0000_0000, 50, 50)])
}

#[test]
fn a_core_and_its_labels() {
    let folder = Folder::new("good");
    let m = folder.open(&good(), None).unwrap();
    let low = 0x7f12_0000_0000;
    assert_eq!(m.regions.iter().map(|r| (r.from, r.to)).collect::<Vec<_>>(), [(low, low + PAGE + 100), (0xffff_8880_0000_0000, 0xffff_8880_0000_0032)]);
    assert_eq!(m.regions[0].parts[0].label, Some(Label::Text("rw- /usr/lib/a.so".into())));
    assert_eq!(m.closed.iter().map(|c| (c.start, c.length, c.state)).collect::<Vec<_>>(), [(low + PAGE + 100, PAGE - 100, State::Unreadable), (low + 8 * PAGE, PAGE, State::Unreadable)]);
    assert_eq!(m.closed[1].label, Some(Label::Bytes(b"rw- /tmp/\xff".to_vec())));
    let mut b = [0; 200];
    assert_eq!(m.window(low + PAGE - 50, low + PAGE + 100).bytes(0, &mut b[..150]), Ok(150));
    assert!((0..150).all(|n| b[n as usize] == byte(low + PAGE - 50 + n)));
}

#[test]
fn files_that_the_dump_left_out() {
    let folder = Folder::new("left-out");
    let files: [(u64, u64, &[u8]); 4] = [(PAGE, 5 * PAGE, b"/a"), (4 * PAGE, 6 * PAGE, b"/b"), (9 * PAGE, 8 * PAGE, b"/c"), (20 * PAGE, 21 * PAGE, b"/d")];
    let m = folder.open(&core(&files, &[(2 * PAGE, PAGE, PAGE), (20 * PAGE, 9, PAGE)]), None).unwrap();
    let closed: Vec<_> = m.closed.iter().map(|c| (c.start, c.length, c.label.as_ref().unwrap().as_bytes().to_vec())).collect();
    assert_eq!(closed, [(PAGE, PAGE, b"/a".to_vec()), (3 * PAGE, 2 * PAGE, b"/a".to_vec()), (5 * PAGE, PAGE, b"/b".to_vec()), (20 * PAGE + 9, PAGE - 9, b"rw- /d".to_vec())]);
    assert_eq!(read_all(&m), PAGE + 9);
}

#[test]
fn a_list_wins_over_the_file() {
    let folder = Folder::new("list");
    let m = folder.open(&good(), Some(b"# a list\n0x10 16 0 a b\n64 0x10 -\n")).unwrap();
    assert_eq!((m.regions.len(), m.regions[0].from, m.closed[0].start), (1, 16, 64));
    assert_eq!(m.regions[0].parts[0].label, Some(Label::Text("a b".into())));
    for bad in [&b"5"[..], b"1 2 x", b"1 -2 3", b"+1 2 3", b"0x+1 2 3", b"0 9 0\n5 9 0", b"18446744073709551615 9 0", b"\xff 1 1"] {
        assert!(folder.open(&good(), Some(bad)).is_err(), "{}", bad.escape_ascii());
    }
}

#[test]
fn every_prefix() {
    let folder = Folder::new("prefix");
    let all = good();
    for n in 0..all.len() {
        // Where the segments are cut, one length says as much as another.
        if n > 1000 && n % 97 > 0 {
            continue;
        }
        if let Ok(m) = folder.open(&all[..n], None) {
            assert!(read_all(&m) <= n as u64);
        }
    }
}

/// A long name that all segments share takes memory once.
#[test]
fn a_name_for_every_segment() {
    let folder = Folder::new("names");
    let (name, count) = (vec![b'n'; 32 << 20], 60_000u64);
    let segments: Vec<_> = (0..count).map(|n| (n * 2 * PAGE, 0, PAGE)).collect();
    let begun = Instant::now();
    let m = folder.open(&core(&[(0, u64::MAX, &name)], &segments), None).unwrap();
    // The host takes 64 MiB of names.
    assert!(!m.whole && m.closed.len() < count as usize && begun.elapsed() < Duration::from_secs(60));
}

fn next(seed: &mut u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed
}

#[test]
fn random_damage() {
    let seconds = std::env::var("PPARSE_FUZZ_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    let mut seed = if seconds > 0 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u64 | 1 } else { 0x1234_5678_9abc_def1 };
    println!("seed {seed}");
    let folder = Folder::new("damage");
    let (all, list, until) = (good(), &b"0x10 16 0 a b\n64 0x10 -\n4096 200 100 x\n"[..], Instant::now() + Duration::from_secs(seconds));
    let (mut round, mut opened) = (0, 0);
    while round < 4000 || Instant::now() < until {
        round += 1;
        let beside = round % 4 == 0;
        let mut data = if beside { list.to_vec() } else { all.clone() };
        // Most of the numbers are at the beginning.
        let near = if beside { data.len() } else { 64 + 56 * 5 + 200 };
        for _ in 0..1 + next(&mut seed) % 4 {
            let at = next(&mut seed) as usize % near;
            data[at] = match next(&mut seed) % 4 {
                0 => 0xff,
                1 => 0,
                2 => data[at] ^ 1 << (next(&mut seed) % 8),
                _ => next(&mut seed) as u8,
            };
        }
        let made = if beside { folder.open(&all, Some(&data)) } else { folder.open(&data, None) };
        match made {
            Ok(m) => {
                opened += 1;
                // Segments can name the same bytes, but each at most once.
                assert!(read_all(&m) <= 8 * all.len() as u64);
            }
            Err(e) => assert!(e.starts_with("the source says"), "{e}"),
        }
    }
    assert!(opened > round / 20, "{opened} of {round}");
}
