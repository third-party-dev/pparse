//! The header, and the parts behind it.

use alloc::vec;
use alloc::vec::Vec;
use pparse_digest::crc32;
use pparse_sdk::disk::{Fields, Say};
use pparse_sdk::fs::*;
use pparse_sdk::msg::ErrorCode;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::{File, Stop, bad, digits};

pub const MARK: &[u8] = &[0x27, 0x05, 0x19, 0x56];
pub const HEAD: u64 = 64;
/// Parts of one image.
const PARTS: usize = 256;

const HEADER: &str = "the header is damaged";
const SUM: &str = "the checksum of the header is wrong";
const LONGER: &str = "its parts are longer than the image";
const MANY: &str = "it has more parts than are read";

const OSES: &str = "openbsd netbsd freebsd 4_4bsd linux svr4 esix solaris irix sco dell ncr lynxos vxworks psos qnx u-boot rtems artos unity integrity ose plan9 openrtos arm-trusted-firmware tee opensbi efi elf";
const ARCHES: &str = "alpha arm x86 ia64 mips mips64 powerpc s390 sh sparc sparc64 m68k nios microblaze nios2 blackfin avr32 st200 sandbox nds32 or1k arm64 arc x86_64 xtensa riscv";
const TYPES: &str = "standalone kernel ramdisk multi firmware script filesystem flat_dt kwbimage imximage ublimage omapimage aisimage kernel_noload pblimage mxsimage gpimage atmelimage socfpgaimage x86_setup lpc32xximage loadable rkimage rksd rkspi zynqimage zynqmpimage zynqmpbif fpga vybridimage tee firmware_ivt pmmc stm32image socfpgaimage_v1 mtk_image imx8mimage imx8image copro sunxi_egon sunxi_toc0 fdt_legacy";
const PACKERS: &str = "none gzip bzip2 lzma lzo lz4 zstd";

const MULTI: u8 = 4;
const SCRIPT: u8 = 6;

fn b32(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 4).map_or(0, |b| u64::from(u32::from_be_bytes([b[0], b[1], b[2], b[3]])))
}

/// What a number is called in U-Boot, or the number.
fn word(names: &'static str, first: u8, n: u8) -> Say {
    n.checked_sub(first).and_then(|n| names.split(' ').nth(usize::from(n))).map_or(Say::Int(u64::from(n)), Say::Word)
}

pub struct Head {
    pub size: u64,
    /// Is its own checksum right?
    pub right: bool,
    sum: u32,
    kind: u8,
    value: Fields,
}

impl Head {
    pub fn parse(b: &[u8]) -> Option<Head> {
        let b = b.get(..HEAD as usize).filter(|b| b.starts_with(MARK))?;
        let whole = [&b[..4], &[0; 4], &b[8..]].concat();
        let right = crc32(&whole) as u64 == b32(b, 4);
        let [os, arch, kind, packer] = [b[28], b[29], b[30], b[31]];
        // Without a right checksum, only what is likely.
        if !right && (os > 40 || arch > 40 || kind == 0 || kind > 60 || packer > 10) {
            return None;
        }
        let name = b[32..].split(|c| *c == 0).next().unwrap_or(&[]).to_vec();
        let value = vec![
            ("name", Say::Text(name)),
            ("type", word(TYPES, 1, kind)),
            ("arch", word(ARCHES, 1, arch)),
            ("os", word(OSES, 1, os)),
            ("compression", word(PACKERS, 0, packer)),
            ("load", Say::Int(b32(b, 16))),
            ("entry", Say::Int(b32(b, 20))),
            ("crtime", Say::Int(b32(b, 8))),
            ("size", Say::Int(b32(b, 12))),
        ];
        Some(Head { size: b32(b, 12), right, sum: b32(b, 24) as u32, kind, value })
    }
}

#[derive(Default)]
pub struct Image {
    /// Where it ends, once all was read.
    end: u64,
}

fn part(index: usize, at: u64, n: u64, sums: Vec<Sum>) -> Give {
    Give::Node(Node { value: vec![("name", Say::Text(digits(index as u64))), ("size", Say::Int(n))], data: Some(vec![Piece::Disk(at, n)]), sums, ..Node::default() })
}

impl Volume for Image {
    const ID: &'static str = "uimage";
    const MESSAGES: &'static [&'static str] = &[HEADER, SUM, LONGER, MANY];
    const CUT: &'static str = "the file ends before the image does";

    fn new() -> Self {
        Image::default()
    }

    fn next(&mut self, f: &File) -> Result<Option<Vec<Give>>, Stop> {
        if self.end > 0 {
            return if self.end > f.end() { Err(Stop::Miss(Miss::Cut)) } else { Ok(None) };
        }
        let Some(h) = Head::parse(f.get(0, HEAD)?) else { return bad(HEADER) };
        let mut out: Vec<Give> = h.value.into_iter().map(|(k, v)| Give::Set(k, v)).collect();
        if !h.right {
            out.push(Give::Error(ErrorCode::Malformed, SUM));
        }
        out.push(Give::Node(Node::area("header", 0, HEAD)));
        let end = HEAD + h.size;
        let sums = vec![Sum::Crc32(h.sum)];
        if h.kind != MULTI && h.kind != SCRIPT {
            out.push(part(0, HEAD, h.size, sums));
        } else {
            let (mut sizes, mut at) = (Vec::new(), HEAD);
            loop {
                if at + 4 > end {
                    out.push(Give::Error(ErrorCode::Malformed, LONGER));
                    break;
                }
                let n = b32(f.around(at, 4)?, 0);
                at += 4;
                if n == 0 {
                    break;
                }
                if sizes.len() >= PARTS {
                    out.push(Give::Error(ErrorCode::Limit, MANY));
                    break;
                }
                sizes.push(n);
            }
            out.push(Give::Node(Node::area("table", HEAD, at - HEAD)));
            for (i, n) in sizes.into_iter().enumerate() {
                if at + n > end {
                    out.push(Give::Error(ErrorCode::Malformed, LONGER));
                    break;
                }
                out.push(part(i, at, n, Vec::new()));
                at = (at + n).next_multiple_of(4);
            }
            // The checksum is that of all parts, with the table.
            if end <= f.end() {
                out.push(Give::Node(Node { sums, ..Node::area("data", HEAD, h.size) }));
            }
        }
        self.end = end;
        Ok(Some(out))
    }

    fn used(&self, _: u64) -> u64 {
        self.end
    }

    fn save(&self, to: &mut Saver) {
        to.int(self.end);
    }

    fn load(from: &mut Loader) -> Option<Self> {
        Some(Image { end: from.int()? })
    }
}
