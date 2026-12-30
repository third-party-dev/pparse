# FORMAT: UBI, volumes on raw flash

Status: complete   Updated: 2026-12-30
(complete = the volumes are the same bytes that `ubinize` was given)
Blocked: none
Producer(s): Linux on NAND and NOR flash, `ubinize`; routers, cameras, industrial boards        Extensions: `.ubi`        Issue: yannt-lfp3.26

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| `ubi-media.h`, as in U-Boot | source | the headers, the table of the volumes | facts only |
| `ubinize` of mtd-utils 2.3.0 | seen | new images: NAND, parts of pages, NOR, static and dynamic volumes, alignment | `python/tests/test_ubi.py` |
| Linux, how UBI attaches a chip | memory | which of two blocks counts, what a block that isn't there reads as | no image of a chip in use was looked at |

## Samples
`fixtures/flash/chip.ubi`, made by `fixtures/generators/ubi.py`, since `ubinize` writes only new images: blocks out of order, an older one, a copy that wasn't finished. The tests make others with `ubinize`, where it is installed.

## Identification
`UBI#` and version 1 at 0, with a right checksum of the header, `STRUCTURE`. In a hunt, the judge reads the headers of up to 1,500 blocks. If the image ends before that, the end is exact; otherwise the parser finds it.

## Structures
Numbers are big-endian. The CRC-32 is that of zlib without the last step, so all bits are the other way round.

- **The first header** (64 bytes at 0): `UBI#`, version (4, 1), how often the block was erased (8, 8), place of the second header (16, 4) and of the bytes (20, 4), number of the image (24, 4), CRC (60, 4).
- **The second header** (64 bytes): `UBI!`, version (4, 1), 1 dynamic or 2 static (5, 1), whether it is a copy (6, 1), volume (8, 4), block in it (12, 4), length of the bytes (20, 4), blocks of a static volume (24, 4), bytes at the end that aren't used (28, 4), CRC of the bytes (32, 4), a number that counts up (40, 8), CRC (60, 4). A free block
  has `ff` here.
- **Volume `7fffefff`** has the table, in block 0 and again in block 1: up to 128 records of 172 bytes: blocks (0, 4; 0 is no volume), alignment (4, 4), bytes that aren't used (8, 4), type (12, 1), whether it is being replaced (13, 1), length of the name (14, 2), name (16, 128), flags (144, 1; bit 0: it grows to fill the chip), CRC (168, 4).
  Numbers above are for UBI itself, such as the *fastmap*, a list of all blocks that isn't needed here.

**The size of a block** is nowhere. It is the smallest power of two at which, or at three times which, another block begins with the same numbers. So the second block can be damaged.

**Two blocks with the same number:** the higher count is right. If that is a copy, the CRC of its bytes has to be right, or else the other one counts.

## What the parser says
See spec/disks.md. Errors of the root: damaged headers, a table that is missing (the volumes have no names then, and are as long as what is there), a single block. A static volume says if it isn't complete or was being replaced.

- The image ends with the last block that has a header, before 256 without one, or before a block of another image.
- At most 131,072 blocks are looked at.

## Not done
The CRC of the bytes of static volumes isn't compared, but for copies. Dumps with the spare bytes of each page are yannt-lfp3.29.
