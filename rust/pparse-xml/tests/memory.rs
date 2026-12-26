//! Writing a store of a million nodes needs only a small, constant amount of memory: the writer holds one
//! record at a time. The test builds the store, then writes the document to a sink that counts bytes and
//! checks that the process's peak resident size (`VmHWM`, Linux) grew by less than a few MiB while writing
//! 400 MB of XML. Run it in release mode (`cargo test --release -p pparse-xml --test memory`): building
//! the store takes a few seconds there. (No custom allocator: the repository keeps `unsafe` in the
//! platform layer only.)

use pparse_cbor::Value;
use pparse_core::*;
use pparse_xml::{Fidelity, write_store};
use std::io::Write;

/// Peak resident set size in KiB; `None` where /proc is not available.
fn peak_kib() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    s.lines().find(|l| l.starts_with("VmHWM:"))?.split_whitespace().nth(1)?.parse().ok()
}

struct CountingSink(u64);

impl Write for CountingSink {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0 += b.len() as u64;
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_million_nodes_are_written_in_bounded_memory() {
    const N: u64 = 1_000_000;
    let p = ParserIdentity { id: "syn", version: "1", fixed: null_digest() };
    let mut s = Store::new();
    let src = s.source_add("file:///synthetic", SourceKind::File, EndState::Final(N * 8));
    let root = s.node_add(None, "root", Some(Extent { source: src, offset: 0, length: N * 8 }), &p, &Value::Null).unwrap();
    for i in 0..N {
        s.node_add(Some(root), "leaf", Some(Extent { source: src, offset: i * 8, length: 8 }), &p, &Value::Int(i as i128)).unwrap();
    }
    for fid in [Fidelity::Resume, Fidelity::Values, Fidelity::Index] {
        let before = peak_kib();
        let mut sink = CountingSink(0);
        write_store(&s, fid, &mut sink).unwrap();
        assert!(sink.0 > N * 200, "{fid:?}: only {} bytes written", sink.0);
        if let (Some(b), Some(a)) = (before, peak_kib()) {
            eprintln!("{fid:?}: {} MB of XML, peak resident size {b} -> {a} KiB", sink.0 / 1_000_000);
            assert!(a - b < 4096, "{fid:?}: the peak grew by {} KiB while writing {} MB", a - b, sink.0 / 1_000_000);
        }
    }
}
