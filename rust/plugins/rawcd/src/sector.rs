//! One sector as it is on the disc: a mark, its own address, the data, and what is for finding and repairing errors.

pub const SYNC: &[u8] = &[0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0];
/// The mark, the address, and the mode.
pub const HEAD: u64 = 16;
/// Sectors alone, and with 96 bytes of subchannels behind each.
pub const SIZES: [u64; 2] = [2352, 2448];
/// Without the first 16 bytes. Then only the image of a disc shows that they are sectors.
pub const HEADLESS: u64 = 2336;
/// Sectors in a second, and on the longest disc.
pub const SECOND: u64 = 75;
pub const LONGEST: u64 = 100 * 60 * SECOND;

/// The number of a sector, counted from the first one of the first track, and its mode. The address on the disc is minutes, seconds and sectors in decimal digits, and begins two seconds earlier.
pub fn head(b: &[u8]) -> Option<(i64, u8)> {
    if b.len() < HEAD as usize || !b.starts_with(SYNC) {
        return None;
    }
    let digits = |x: u8| (x >> 4 < 10 && x & 15 < 10).then(|| i64::from(x >> 4) * 10 + i64::from(x & 15));
    let (m, s, f) = (digits(b[12])?, digits(b[13]).filter(|s| *s < 60)?, digits(b[14]).filter(|f| *f < 75)?);
    Some((((m * 60 + s) * 75 + f) - 150, b[15]))
}

const fn table() -> [u32; 256] {
    let mut t = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 == 1 { c >> 1 ^ 0xd801_8001 } else { c >> 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
}

static TABLE: [u32; 256] = table();

/// The checksum of a sector (EDC).
pub fn edc(b: &[u8]) -> u32 {
    b.iter().fold(0, |c, x| c >> 8 ^ TABLE[(c as u8 ^ x) as usize])
}

/// Is the checksum of a whole sector right? One without a checksum is.
pub fn right(b: &[u8]) -> bool {
    let Some((_, mode)) = head(b) else { return false };
    // In mode 2, bit 5 of the third byte behind the head tells the second form, with more data and an optional checksum.
    let (from, to) = match mode {
        1 => (0, 2064),
        2 if b[16..20] == b[20..24] && b[18] & 0x20 == 0 => (16, 2072),
        2 if b[16..20] == b[20..24] => (16, 2348),
        _ => return true,
    };
    let is = u32::from_le_bytes([b[to], b[to + 1], b[to + 2], b[to + 3]]);
    is == edc(&b[from..to]) || to == 2348 && is == 0
}
