//! Dumps of NAND flash. Each page of such a chip has some spare bytes behind it, for checksums and marks, and a dump can have them, too.

use crate::reads::Miss;
use crate::walk::File;

/// The bytes of a page, and the spare ones behind it, as the chips have them.
pub const PAGES: [(u64, u64); 13] =
    [(512, 16), (2048, 64), (2048, 128), (4096, 128), (4096, 218), (4096, 224), (4096, 256), (8192, 256), (8192, 436), (8192, 448), (8192, 640), (8192, 744), (16384, 1280)];

/// Pages at the beginning that are looked at, and erase blocks behind them.
const FIRST: u64 = 16;
const BLOCKS: u64 = 12;
/// So many of these pages have to be in use.
const USED: u64 = 4;

/// Which of [`PAGES`] a dump with spare bytes has. Two of these bytes are `ff` in every good block: the mark of a bad one.
pub fn spare(f: &File) -> Result<Option<(u64, u64)>, Miss> {
    let (mut miss, mut found) = (false, None);
    for (page, spare) in PAGES {
        let step = page + spare;
        let mark = if page == 512 { 4 } else { 0 };
        let blocks = [32, 64, 128].into_iter().flat_map(|n| (1..=BLOCKS).map(move |i| i * n));
        let (mut used, mut wrong, mut cut) = (0, false, false);
        for (n, i) in (0..FIRST).chain(blocks).enumerate() {
            // The first pages say for most sizes that they are wrong.
            if n == 4 && cut {
                break;
            }
            let at = i * step;
            if at + step > f.end() {
                continue;
            }
            // The mark, with the last bytes of the page in front of it.
            match (f.get(at, 8), f.get(at + page - 8, 8 + mark + 2)) {
                (Ok(head), Ok(tail)) => {
                    wrong |= tail[8 + mark as usize..] != [0xff; 2];
                    used += u64::from(head.iter().chain(&tail[..8]).any(|b| *b != 0xff));
                }
                _ => cut = true,
            }
            if wrong {
                break;
            }
        }
        if wrong {
            continue;
        }
        miss |= cut;
        if !cut && used >= USED {
            found = found.or(Some((page, spare)));
        }
    }
    if miss { Err(Miss::Need) } else { Ok(found) }
}
