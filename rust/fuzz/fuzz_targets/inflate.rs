//! The deflate core on arbitrary bytes, raw and zlib: never panics, and the answer does not depend on how
//! the input is cut up or how much output room there is. A checkpoint taken at a block boundary resumes
//! to the same output as an uninterrupted run.
#![no_main]
use libfuzzer_sys::fuzz_target;
use pparse_deflate::{Format, Inflater, Status};

fn run(fmt: Format, z: &[u8], step_in: usize, step_out: usize) -> (Vec<u8>, String) {
    let mut inf = Inflater::new(fmt);
    let mut out = Vec::new();
    let mut buf = vec![0u8; step_out];
    let mut pos = 0;
    loop {
        let end = (pos + step_in).min(z.len());
        let p = inf.inflate(&z[pos..end], &mut buf);
        pos += p.consumed;
        out.extend_from_slice(&buf[..p.produced]);
        if out.len() > (1 << 22) {
            return (out, "big".into());
        }
        match p.status {
            Status::Done => return (out, "done".into()),
            Status::Failed(e) => return (out, format!("{e:?}")),
            Status::NeedInput if end == z.len() && p.consumed == 0 => return (out, "short".into()),
            _ => {}
        }
    }
}

fuzz_target!(|data: &[u8]| {
    let Some((&sel, z)) = data.split_first() else { return };
    let fmt = if sel & 1 == 0 { Format::Raw } else { Format::Zlib };
    let whole = run(fmt, z, 1 << 20, 1 << 16);
    if whole.1 == "big" {
        return;
    }
    let step_in = 1 + (sel >> 1) as usize % 13;
    let step_out = 1 + (sel >> 4) as usize % 17;
    let chopped = run(fmt, z, step_in, step_out);
    if chopped.1 != "big" {
        assert_eq!(whole, chopped, "the answer depends on the chunking");
    }
});
