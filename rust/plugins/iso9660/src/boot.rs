//! El Torito: the catalog of what a computer can start from.

use alloc::vec::Vec;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::File;

use crate::desc::{SECTOR, n16, n32};

/// The entries of one sector.
const ENTRY: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Boot {
    pub platform: u8,
    pub bootable: bool,
    /// What the computer shall take it for: 0 is nothing, 1 to 3 a floppy disk, 4 a hard disk.
    pub media: u8,
    /// Sectors of 512 bytes that are loaded at first.
    pub load: u64,
    /// The sector where it begins.
    pub at: u64,
}

impl Boot {
    pub fn platform(&self) -> &'static str {
        match self.platform {
            0 => "x86",
            1 => "powerpc",
            2 => "mac",
            0xef => "efi",
            _ => "other",
        }
    }
    pub fn media(&self) -> &'static str {
        ["none", "floppy-1.2M", "floppy-1.44M", "floppy-2.88M", "hard-disk", "other"][usize::from(self.media.min(5))]
    }

    /// How long the image is. Nothing says it, so it is the size of the disk that it stands for, or of the FAT in it, or what is loaded.
    pub fn size(&self, f: &File) -> Result<u64, Miss> {
        let fixed = match self.media {
            1 => 1_228_800,
            2 => 1_474_560,
            3 => 2_949_120,
            _ => 0,
        };
        if fixed > 0 {
            return Ok(fixed);
        }
        let b = f.around(self.at * SECTOR, 512)?;
        let sector = n16(b, 11);
        let fat = b[510..] == [0x55, 0xaa] && matches!(b[0], 0xeb | 0xe9) && sector.is_power_of_two() && (512..=4096).contains(&sector) && (1..=2).contains(&b[16]);
        let long = if self.media == 4 {
            (0..4).map(|i| (n32(b, 446 + 16 * i + 8) + n32(b, 446 + 16 * i + 12)) * 512).max()
        } else {
            fat.then(|| sector * if n16(b, 19) != 0 { n16(b, 19) } else { n32(b, 32) })
        };
        Ok(long.unwrap_or(0).max(self.load * 512))
    }
}

/// The entries of the catalog `b`, and whether it is one: 0x55aa in its first entry, and a sum of 0.
pub fn catalog(b: &[u8]) -> (Vec<Boot>, bool) {
    let sum = b[..ENTRY].chunks_exact(2).fold(0u16, |s, c| s.wrapping_add(u16::from_le_bytes([c[0], c[1]])));
    if b[0] != 1 || b[30..32] != [0x55, 0xaa] {
        return (Vec::new(), false);
    }
    let mut out = Vec::new();
    // The entries that still belong to a platform. The first one has no header of its own.
    let (mut platform, mut left, mut last) = (b[1], 1, false);
    for e in b[ENTRY..].chunks_exact(ENTRY) {
        if left > 0 {
            // An entry can go on in others.
            if e[0] == 0x44 {
                continue;
            }
            left -= 1;
            let boot = Boot { platform, bootable: e[0] == 0x88, media: e[1] & 15, load: n16(e, 6), at: n32(e, 8) };
            if boot.at != 0 {
                out.push(boot);
            }
        } else if matches!(e[0], 0x90 | 0x91) && !last {
            (platform, left, last) = (e[1], n16(e, 2), e[0] == 0x91);
        } else if e[0] != 0x44 {
            break;
        }
    }
    (out, sum == 0)
}
