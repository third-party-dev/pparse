# FORMAT: Android boot images and dtbo.img

Status: complete   Updated: 2026-12-30
(complete = all parts and all fields that `unpack_bootimg` and `mkdtboimg dump` of Android give)
Blocked: none
Producer(s): `mkbootimg`, `mkdtboimg`; every device with Android        Extensions: `.img`        Issue: yannt-lfp3.39

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| AOSP, `system/tools/mkbootimg` (`include/bootimg/bootimg.h`, `mkbootimg.py`, `unpack_bootimg.py`) | source, Apache 2.0 | versions 0 to 4 of `boot.img`, 3 and 4 of `vendor_boot.img` | facts only |
| AOSP, `system/libufdt/utils/src` (`dt_table.h`, `mkdtboimg.py`) | source, Apache 2.0 | versions 0 and 1 of the table | facts only |
| Older boot loaders of Qualcomm; MediaTek's header | from memory | the size of the device trees in place of the version; 512 bytes in front of a part | only our own images were looked at |

No image of a real device was looked at.

## Samples
`fixtures/boot`, made by `fixtures/generators/android_boot.py`. Once, on 2026-12-30, its images of versions 0 to 4 with pages of 2 to 16 KiB, a vendor's image of version 4 and a table of version 0 were compared with those that `mkbootimg.py` and `mkdtboimg.py` make of the same parts. They are the same bytes.

## Identification
`ANDROID!`, `VNDRBOOT` or `d7 b7 ab 1e` at 0, `STRUCTURE`: a page of 512 bytes to 1 MiB, a kernel or a ramdisk, and zeros where versions 3 and 4 have them. There is no checksum of the header. In a hunt, an image is `sure` if a part begins as a kernel, a ramdisk or a device tree does. The end is that of the last page.

## Structures
Numbers are little-endian. Each part begins on a page: first the header, then the parts in the order below. A part of the size 0 isn't there.

**boot.img, versions 0 to 2:** sizes and addresses of the kernel (8, 12), of the ramdisk (16, 20) and of the second stage (24, 28), address of the tags (32), page (36), version (40), version of Android (44), name of the board (48, 16), arguments of the kernel (64, 512), a number, mostly a SHA-1 of the parts (576, 32), more arguments (608, 1024).
Version 1 adds overlays for recovery: size (1632), place (1636, 8), and the size of the header (1644). Version 2 adds a device tree: size (1648), address (1652, 8).

- **Version of Android:** three times 7 bits from bit 31 on, then the year less 2000 (7 bits) and the month (4 bits) of the security patches.

**Versions 3 and 4:** a page always has 4096 bytes. Size of the kernel (8) and of the ramdisk (12), version of Android (16), size of the header (20), 16 zeros, version (40), arguments (44, 1536). Version 4 adds the size of a signature (1580), which is a description of verified boot.

**vendor_boot.img:** version (8), page (12), addresses of the kernel (16) and the ramdisk (20), size of all ramdisks (24), arguments (28, 2048), address of the tags (2076), name of the board (2080, 16), size of the header (2096), size (2100) and address (2104, 8) of the device tree. Version 4 adds a table and a bootconfig: size of the table (2112), number (2116) and size (2120) of its rows, size of the bootconfig (2124). The parts are the ramdisks, the device tree, the table, the bootconfig.
A row: size, place in the ramdisks, type (0, 4, 8), name (12, 32), sixteen numbers of the hardware (44).

**dtbo.img**, big-endian: size of all (4), of the header (8) and of a row (12), number of rows (16), where they are (20), page (24), version (28). A row: size, place, id, revision (0, 4, 8, 12), and four numbers (16). In version 1, the lowest 4 bits of the first of these say how the tree is compressed: 1 zlib, 2 gzip.

## What vendors change
It is reported, and nothing is guessed:

- A version above 4 in `boot.img` is the size of the device trees (`QCDT`) in images from before there were versions. They are the part `dt`, behind the second stage.
- MediaTek puts 512 bytes in front of a kernel or a ramdisk (`88 16 88 58`, size, name). The part has `wrapper`.
- What is behind the last page, such as Samsung's `SEANDROIDENFORCE`, isn't part of the image.
