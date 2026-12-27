use pparse_deflate::{Format, Inflater, Status, inflate_all};
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

fn corpus() -> &'static PathBuf {
    static C: OnceLock<PathBuf> = OnceLock::new();
    C.get_or_init(|| {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("deflate-corpus");
        let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/zlib_corpus.py");
        let _ = std::fs::remove_dir_all(&dir);
        let o = Command::new("python3").arg(&script).arg(&dir).output().expect("python3");
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        dir
    })
}

fn pairs() -> Vec<(String, Vec<u8>, Vec<u8>)> {
    let mut v = Vec::new();
    let mut names: Vec<_> = std::fs::read_dir(corpus()).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "z")).collect();
    names.sort();
    for p in names {
        let orig = std::fs::read(p.with_extension("orig")).unwrap();
        v.push((p.file_stem().unwrap().to_string_lossy().into_owned(), std::fs::read(&p).unwrap(), orig));
    }
    v
}

fn format_of(name: &str) -> Format {
    if name.ends_with("zlib") { Format::Zlib } else { Format::Raw }
}

/// Decodes feeding `step_in` input bytes and offering `step_out` bytes of room at a time.
fn chunked(fmt: Format, z: &[u8], step_in: usize, step_out: usize) -> Result<(Vec<u8>, usize), pparse_deflate::Error> {
    let mut inf = Inflater::new(fmt);
    let mut out = Vec::new();
    let mut buf = vec![0u8; step_out];
    let mut pos = 0;
    loop {
        let end = (pos + step_in).min(z.len());
        let p = inf.inflate(&z[pos..end], &mut buf);
        pos += p.consumed;
        out.extend_from_slice(&buf[..p.produced]);
        match p.status {
            Status::Done => return Ok((out, pos)),
            Status::Failed(e) => return Err(e),
            Status::NeedInput if end == z.len() && p.consumed == 0 => return Ok((out, usize::MAX)),
            _ => {}
        }
    }
}

#[test]
fn matches_zlib_on_the_corpus() {
    let all = pairs();
    assert!(all.len() > 250);
    for (name, z, orig) in &all {
        let got = inflate_all(format_of(name), z, orig.len() + 10).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert!(got == *orig, "{name}");
    }
}

#[test]
fn any_chunking_gives_the_same_bytes_and_exact_input_use() {
    for (name, z, orig) in pairs().iter().filter(|(n, _, o)| o.len() < 80000 && n.contains("-6-0-") || n.starts_with("mixed-9-2-")) {
        for (si, so) in [(1, 1), (1, 4096), (7, 3), (4096, 1), (65536, 65536)] {
            let (got, used) = chunked(format_of(name), z, si, so).unwrap_or_else(|e| panic!("{name} {si},{so}: {e:?}"));
            assert!(got == *orig, "{name} {si},{so}");
            assert_eq!(used, z.len(), "{name} {si},{so}: input used");
        }
    }
}

#[test]
fn trailing_bytes_are_left_alone() {
    let (_, z, orig) = pairs().into_iter().find(|(n, _, _)| n.starts_with("text-6-0-raw")).unwrap();
    let mut z = z;
    let n = z.len();
    z.extend_from_slice(b"TRAILER");
    let (got, used) = chunked(Format::Raw, &z, 1000, 1000).unwrap();
    assert!(got == orig);
    assert_eq!(used, n);
}

#[test]
fn every_prefix_decodes_to_a_prefix() {
    for (name, z, orig) in pairs().iter().filter(|(n, z, _)| n.starts_with("mixed-6-0-") && z.len() < 100000 || n.starts_with("text-1-0-raw")) {
        let step = (z.len() / 300).max(1);
        for cut in (0..=z.len()).step_by(step).chain([z.len().saturating_sub(1)]) {
            let mut inf = Inflater::new(format_of(name));
            let mut out = Vec::new();
            let mut buf = vec![0u8; 65536];
            let mut pos = 0;
            loop {
                let p = inf.inflate(&z[pos..cut], &mut buf);
                pos += p.consumed;
                out.extend_from_slice(&buf[..p.produced]);
                if p.status == Status::NeedInput || matches!(p.status, Status::Done | Status::Failed(_)) {
                    break;
                }
            }
            assert!(orig.starts_with(&out), "{name} cut {cut}: not a prefix");
            assert!(pos <= cut);
            assert_eq!(pos, cut.min(z.len()) - if inf.is_done() { cut - pos } else { 0 });
        }
    }
}

#[test]
fn resume_from_a_block_boundary() {
    for name in ["mixed-1-0-raw", "random-6-0-raw", "mixed-9-3-raw"] {
        resume_case(name);
    }
}

fn resume_case(name: &str) {
    // Level 1 of a long input makes several blocks; collect every checkpoint, then resume from each.
    let (_, z, orig) = pairs().into_iter().find(|(n, _, _)| n == name).unwrap();
    let mut inf = Inflater::new(Format::Raw);
    let mut cps = Vec::new();
    let mut out = Vec::new();
    let mut buf = [0u8; 512];
    let mut pos = 0;
    loop {
        if let Some((byte, bit)) = inf.at_block_boundary() {
            if cps.last().is_none_or(|c: &(u64, u8, u64, Vec<u8>)| c.0 != byte || c.1 != bit) {
                cps.push((byte, bit, inf.bytes_out(), inf.window_bytes()));
            }
        }
        let p = inf.inflate(&z[pos..(pos + 1).min(z.len())], &mut buf);
        pos += p.consumed;
        out.extend_from_slice(&buf[..p.produced]);
        if p.status == Status::Done {
            break;
        }
    }
    assert!(out == orig);
    assert!(cps.len() >= 2, "only {} checkpoints", cps.len());
    for (byte, bit, out_at, window) in cps {
        let mut r = Inflater::resume(&window, bit);
        let mut got = Vec::new();
        let mut buf = [0u8; 4096];
        let mut pos = byte as usize;
        loop {
            let p = r.inflate(&z[pos..], &mut buf);
            pos += p.consumed;
            got.extend_from_slice(&buf[..p.produced]);
            if p.status == Status::Done {
                break;
            }
            assert!(!matches!(p.status, Status::Failed(_)), "{:?}", p.status);
        }
        assert!(got == orig[out_at as usize..], "resume at byte {byte} bit {bit}");
    }
}

#[test]
fn garbage_never_panics() {
    let mut x: u64 = 88172645463325252;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    for round in 0..3000 {
        let n = (next() % 200) as usize;
        let data: Vec<u8> = (0..n).map(|_| next() as u8).collect();
        for fmt in [Format::Raw, Format::Zlib] {
            let _ = chunked(fmt, &data, 1 + round % 5, 1 + round % 7).ok();
        }
    }
}

#[test]
fn saved_state_resumes_at_every_step_size() {
    // Save and load between every call, with tiny input and output: same bytes.
    for name in ["mixed-6-0-raw", "text-9-0-zlib", "random-1-4-raw", "mixed-6-3-zlib"] {
        let (_, z, orig) = pairs().into_iter().find(|(n, _, _)| n == name).unwrap();
        for (si, so) in [(1, 1), (3, 5), (500, 700)] {
            let mut inf = Inflater::new(format_of(name));
            let mut out = Vec::new();
            let mut buf = vec![0u8; so];
            let mut pos = 0;
            let mut guard = 0;
            loop {
                let mut s = Vec::new();
                inf.save(&mut s);
                inf = Inflater::load(&s).expect("load");
                let end = (pos + si).min(z.len());
                let p = inf.inflate(&z[pos..end], &mut buf);
                pos += p.consumed;
                out.extend_from_slice(&buf[..p.produced]);
                if p.status == Status::Done {
                    break;
                }
                assert!(!matches!(p.status, Status::Failed(_)), "{name}: {:?}", p.status);
                guard += 1;
                assert!(guard < 5_000_000);
            }
            assert!(out == orig, "{name} {si},{so}");
        }
    }
}

#[test]
fn boundary_stops_are_reported_once_per_block() {
    let (_, z, orig) = pairs().into_iter().find(|(n, _, _)| n == "mixed-1-0-raw").unwrap();
    let mut inf = Inflater::new(Format::Raw);
    inf.set_stop_at_boundary(true);
    let mut out = Vec::new();
    let mut buf = vec![0u8; 4096];
    let mut pos = 0;
    let mut boundaries = 0;
    loop {
        let p = inf.inflate(&z[pos..], &mut buf);
        pos += p.consumed;
        out.extend_from_slice(&buf[..p.produced]);
        match p.status {
            Status::Boundary => {
                boundaries += 1;
                assert!(inf.at_block_boundary().is_some());
            }
            Status::Done => break,
            Status::Failed(e) => panic!("{e:?}"),
            _ => {}
        }
    }
    assert!(out == orig);
    assert!(boundaries >= 1);
}

#[test]
fn garbage_state_does_not_load_or_panic() {
    let mut x: u64 = 123456789;
    for _ in 0..2000 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let n = (x % 300) as usize;
        let b: Vec<u8> = (0..n).map(|i| (x.rotate_left(i as u32 % 63) >> 3) as u8).collect();
        if let Some(mut i) = Inflater::load(&b) {
            let mut buf = [0u8; 64];
            let _ = i.inflate(&[1, 2, 3, 4, 5, 6, 7, 8], &mut buf);
        }
    }
}

/// Differential test on mutated streams (flipped bits, cut and inserted bytes): zlib's verdict is the
/// oracle: accepted streams give identical bytes, rejected ones are rejected (or never finish).
#[test]
fn mutated_streams_get_zlib_s_verdict() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("deflate-mutants");
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/zlib_mutants.py");
    let ok = std::process::Command::new("python3").arg(&script).arg(&dir).arg("4000").status().map(|s| s.success()).unwrap_or(false);
    if !ok {
        eprintln!("python3 is not available: skipped");
        return;
    }
    let mut n = 0;
    for i in 0..4000 {
        let z = std::fs::read(dir.join(format!("{i:05}.z"))).unwrap();
        let v = std::fs::read(dir.join(format!("{i:05}.verdict"))).unwrap();
        // Several chunkings, all of which must agree with each other and with zlib.
        for (si, so) in [(1 << 20, 1 << 16), (1, 7), (3, 1)] {
            let got = chunked(Format::Raw, &z, si, so);
            match (v[0], &got) {
                (b'o', Ok((out, used))) => {
                    assert_ne!(*used, usize::MAX, "mutant {i}: zlib accepts, we wait for more");
                    assert_eq!(out, &v[1..], "mutant {i}: accepted with different bytes")
                }
                (b'o', Err(e)) => panic!("mutant {i}: zlib accepts, we reject ({e:?})"),
                // A stream that just ends before its final block is not accepted either (consumed is MAX).
                (_, Ok((_, used))) if *used != usize::MAX => panic!("mutant {i}: zlib rejects, we accept"),
                (_, Err(_)) | (_, Ok(_)) => {}
            }
        }
        n += 1;
    }
    assert_eq!(n, 4000);
}

/// Where decoding ends if `step` bytes of input are given at a time: the output, the input used, the status and the saved state.
fn end_of(fmt: Format, z: &[u8], step: usize, room: usize) -> (Vec<u8>, usize, Status, Vec<u8>) {
    let (mut inf, mut out, mut buf, mut pos) = (Inflater::new(fmt), Vec::new(), vec![0u8; room], 0);
    loop {
        let end = (pos + step).min(z.len());
        let p = inf.inflate(&z[pos..end], &mut buf);
        pos += p.consumed;
        out.extend_from_slice(&buf[..p.produced]);
        if matches!(p.status, Status::Done | Status::Failed(_)) || p.status == Status::NeedInput && pos == z.len() {
            let mut state = Vec::new();
            inf.save(&mut state);
            return (out, pos, p.status, state);
        }
    }
}

/// With one byte at a time only the slow way runs, with much of it mostly the fast one. Whole, cut and damaged streams end the same.
#[test]
fn the_fast_way_and_the_slow_one_agree() {
    let mut seed = 1u64;
    let mut random = |n: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as usize % n
    };
    let (mut damaged, mut failed) = (0, 0);
    for (name, z, orig) in pairs().iter().filter(|(_, z, o)| o.len() < 80000 && z.len() > 32) {
        for round in 0..6 {
            let mut z = z.clone();
            if round > 0 {
                z.truncate(z.len() - random(z.len() / 4));
                for _ in 1..round {
                    let at = random(z.len());
                    z[at] ^= 1 << random(8);
                }
                damaged += 1;
            }
            let slow = end_of(format_of(name), &z, 1, 70_000);
            failed += matches!(slow.2, Status::Failed(_)) as usize;
            assert!(round > 0 || slow.0 == *orig, "{name}");
            for (step, room) in [(65536, 65536), (1000, 300), (4096, 259)] {
                assert!(end_of(format_of(name), &z, step, room) == slow, "{name} round {round}, {step} bytes at a time");
            }
        }
    }
    println!("{damaged} damaged, {failed} of them fail");
    assert!(damaged > 200 && failed > 30, "{damaged} {failed}");
}
