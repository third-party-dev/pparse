//! The cache for small reads: a parser that goes back and forth between places in a file (a zip's directory at
//! the end, each member's header, the member) reads each part of the file about once.

use pparse_core::{Extent, Sources, Store};
use pparse_platform::{ReadAt, SourceSet};
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

struct Counting {
    data: Vec<u8>,
    read: Arc<AtomicU64>,
}

impl ReadAt for Counting {
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let from = (offset as usize).min(self.data.len());
        let n = buf.len().min(self.data.len() - from);
        buf[..n].copy_from_slice(&self.data[from..from + n]);
        self.read.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
    fn len(&self) -> io::Result<u64> {
        Ok(self.data.len() as u64)
    }
}

#[test]
fn small_reads_in_several_places_read_the_file_about_once() {
    let size = 8 << 20;
    let data: Vec<u8> = (0..size).map(|i: usize| (i * 31 % 251) as u8).collect();
    let read = Arc::new(AtomicU64::new(0));
    let (mut store, mut sources) = (Store::new(), SourceSet::new());
    let id = sources.add_reader(&mut store, "file:///x", Box::new(Counting { data: data.clone(), read: read.clone() }), false).unwrap();
    // Four places, each going forward through its own quarter.
    let quarter = size as u64 / 4;
    for i in 0..quarter / 1000 {
        for place in 0..4 {
            let offset = place * quarter + i * 1000;
            let want = &data[offset as usize..offset as usize + 1000];
            assert_eq!(sources.read_up_to(Extent { source: id, offset, length: 1000 }), want);
        }
    }
    let read = read.load(Ordering::Relaxed);
    assert!(read < size as u64 * 5 / 4, "{read} bytes read of a file of {size}");
    // At the end of the file a read is short, from the cache or not.
    let end = Extent { source: id, offset: size as u64 - 10, length: 100 };
    assert_eq!(sources.read_up_to(end), &data[size - 10..]);
}
