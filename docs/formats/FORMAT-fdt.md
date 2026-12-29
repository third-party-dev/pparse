# FORMAT: flattened device trees, and FIT images of U-Boot

Status: complete for versions 16 and 17   Updated: 2026-12-29
(complete = names and values are the same as those that `dtc -I dtb -O dts` prints, and images the same as those that `dumpimage` takes out, with data in the tree and behind it)
Blocked: none
Producer(s): dtc, the Linux kernel, U-Boot's mkimage, Android (`.dtbo`)        Extensions: `.dtb .dtbo .itb`        Issue: yannt-lfp3.20

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| `dtc` | program | trees of versions 16 and 17, the guess of types | compared with, also on the trees that QEMU ships |
| `mkimage`, `dumpimage` 2025.10 | programs | FIT images, `-E`, `-p`, `-B` | compared with |
| Devicetree Specification, chapter 5 | from memory | header, tokens | confirmed by `dtc` |

## Samples
`fixtures/fdt/board.dtb` and `image.itb`, made by `fixtures/generators/fdt.py`.

## Identification
`d0 0d fe ed` at 0, a version from 16 on that a reader of version 17 can read, and parts that lie inside the length. `STRUCTURE`. A version before 16 is recognized, and `unsupported`. In a hunt, a tree of up to 96 KiB is read to its end, which gives the exact extent; of a longer one, the header gives the length, without the data behind it.

## Structures
All numbers are big endian and have 4 bytes, unless it says something else.

| Offset | What |
| --- | --- |
| 0 | `d0 0d fe ed` |
| 4 | length of all |
| 8, 12, 16 | where the tree, the names and the reserved memory begin |
| 20, 24 | version, and the oldest version that can read it |
| 28 | the processor that starts |
| 32, 36 | length of the names, and of the tree (from version 17 on) |

**Reserved memory:** address and length with 8 bytes each, up to a row of zeros.

**The tree** is a row of tokens, each at a multiple of 4:

| Token | Behind it |
| --- | --- |
| 1 | a node begins: its name, with a zero at the end. That of the root is empty |
| 2 | the node ends |
| 3 | a property: length, place of the name among the names, value |
| 4 | nothing |
| 9 | the tree ends |

Nothing says what a value is. Text, numbers and bytes are told apart by a guess: it is text if it ends with a zero, has only printable characters, and not more zeros than others; it is numbers if the length is a multiple of 4.

**A FIT image** is a tree with a node `images`. Each node in it is an image, with `description`, `type`, `arch`, `os`, `compression`, `load`, `entry`. Its bytes are

- in the property `data`, or
- `data-size` bytes, `data-offset` behind the tree, whose length is filled up to a multiple of 4, or
- `data-size` bytes at `data-position` of the file.

Nodes in it whose name begins with `hash` have `algo` and `value`: the checksum of the bytes as they are stored, so that of the packed ones. Those whose name begins with `signature` have `algo`, and usually `key-name-hint`. `configurations` says which images belong together, and is shown as a part of the tree.

## What the parser says
See spec/disks.md. A tree can be 64 levels deep. At most 32 hashes and signatures of an image are looked at. Checksums are compared for as many bytes as four times the file.

## Open
- Versions before 16 aren't read: no program has written them for 20 years, except when told to.
- Signatures aren't verified, and SHA-1, SHA-384, SHA-512 and MD5 aren't compared.
- Data that is encrypted (`cipher`) is given as it is.
