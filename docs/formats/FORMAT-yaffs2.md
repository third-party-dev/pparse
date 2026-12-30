# FORMAT: YAFFS2 and YAFFS

Status: complete for reading, from the sources and our own images   Updated: 2026-12-30
Blocked: no image of another program was compared: `mkyaffs2image` wasn't at hand
Producer(s): the driver of Aleph One, `mkyaffs2image`; Android until 2.3, and other devices with NAND flash        Extensions: `.yaffs2`, `.yaffs`        Issue: yannt-lfp3.29

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| U-Boot, `fs/yaffs2` (`yaffs_guts.h`, `yaffs_packedtags2.c`, `yaffs_yaffs2.c`, `yaffs_tagscompat.c`) | source | headers, tags, and how a chip is read | facts only |

## Samples
`fixtures/flash/used.yaffs2`, written page by page by `fixtures/generators/yaffs2.py`; the tests make the same for every other size. No dump of a real device was looked at, and none of `mkyaffs2image`.

## Identification
Nothing in it is a signature. The first page is nearly always the header of something in the root directory: a kind (1, 2 or 3), the number 1, and `ff ff`, in either byte order. Then a size of a page, a size of the spare bytes and a place of the tags are looked for with which the first 32 pages agree: the tags of each say header or data, and where they say header, there is one. One in nine of them can be damaged. Without spare bytes, three headers have to follow, whose mode fits their kind.

The end is written nowhere. 256 pages in a row that belong to nothing end the file system. A hunt says `likely`, and doesn't look for another one between the files (evidence `anywhere`).

## Structures
**Tags** (16 bytes, anywhere in the spare bytes; often at 0, 2 or 30): sequence of the erase block (0, 4), number of the file (4, 4), number of the piece (8, 4), bytes in it (12, 4). The piece 0 is the header of the file. If bit 31 of the piece is set, it's a header too, and the rest has more: its lower 28 bits are the parent, bit 30 says that the file was made shorter, and bits 28 to 31 of the number of the file are its kind. An ECC of the tags can follow.

**Tags of YAFFS** (pages of 512 bytes with 16 spare ones): the bytes 0 to 3, 6, 7, 11 and 12 are two numbers: piece (20 bits), copy (2), bytes (10), and file (18), ECC (12). If byte 4 has two or more zero bits, the page no longer counts.

**Header** (512 bytes): kind (0, 4: 1 file, 2 symbolic link, 3 directory, 4 hard link, 5 special), parent (4, 4), `ffff` (8, 2), name (10, 256), mode (268, 4), owner (272), group (276), times (280 access, 284 change of the bytes, 288 change), size (292), number of the file that a hard link means (296), target of a symbolic link (300, 160), device (460), upper half of the size (496), the file whose name it took (504), made shorter (508).

**Numbers:** 1 is the root, 2 `lost+found`, 3 the directory of what has no name any more, 4 that of what was deleted, 10 (hex) and 20 (hex) are lists that a driver keeps for itself.

The page that was written last counts: the higher sequence, and in one block the later page. In YAFFS, the page that isn't marked counts, and of two, the one whose copy has the next number. A header that says that the file was made shorter takes away all older pages behind that size.

## What the parser says
See spec/disks.md. The size is that of the newest header, or the end of the pages that were written after it, as after a power failure.

## Not done
Tags in the page instead of behind it ("inband"). The ECC of the tags isn't compared, and nothing is corrected. Extended attributes. The summaries and the checkpoint aren't used.
