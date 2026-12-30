# FORMAT: dump of a NAND chip with spare bytes

Status: complete for reading   Updated: 2026-12-30
Blocked: none
Producer(s): `nanddump --oob`, programmers for flash chips        Extensions: `.nand`        Issue: yannt-lfp3.29

## Sources
Nobody describes such a file: it's the pages of the chip, each with its spare bytes behind it. The sizes are those of data sheets, as `rust/pparse-sdk/src/flash.rs` lists them. In every block that isn't bad, the first two spare bytes (5 and 6 of small pages) are `ff`: that is where a maker marks bad blocks.

## Samples
`fixtures/flash/chip.nand`, by `fixtures/generators/yaffs2.py`: the chip of `chip.ubi`. No dump of a real device was looked at.

## Identification
The file begins with what the first page begins with, so its first bytes are those of UBI, SquashFS, JFFS2, a device tree or an image of U-Boot. Then up to 52 pages are looked at for each size. All that are there need the two `ff`, and at least 4 have to be in use. If a size fits, the parser takes the place of the other one (`supersedes`). A dump that begins with something else is found if its name ends in `.nand`, or with `--parser nand`. YAFFS2 has its tags in the spare bytes and a parser of its own.

A hunt looks at UBI, SquashFS, device trees and images of U-Boot, and takes the dump to go on to the end.

## Not done
- Controllers that write spare bytes between pieces of a page (Broadcom, Qualcomm with 516 bytes, i.MX) mix them with the data. Such a dump isn't recognized.
- Nothing is corrected with an ECC, and nothing is said about bad blocks. A file system above has its own checksums.
- Where controllers use the first two spare bytes, only a profile helps: `nand-2048-64`.
