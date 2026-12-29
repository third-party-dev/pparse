# FORMAT: SquashFS

Status: complete for 4.0, 1 to 3 only by their superblock   Updated: 2026-12-29
(complete = names, owners, permissions and bytes are the same as those of `unsquashfs`, for all six compressions)
Blocked: none
Producer(s): `mksquashfs`; firmware of routers and cameras, snaps, AppImages, live systems        Extensions: `.squashfs .sqfs .sfs .snap`        Issue: yannt-lfp3.25

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| squashfs-tools 4.3 as in Android (`squashfs_fs.h`, `squashfs_compat.h`) | source | structures of 4.0, superblocks of 1 to 3 | facts only |
| squashfs-tools 4.7.5 (`mksquashfs`, `unsquashfs`) | seen | everything below but the old versions | `python/tests/test_squashfs.py` |

## Samples
`fixtures/disks/squashfs.img` (gzip) and `squashfs-xz.img`, made by `fixtures/generators/squashfs.py`. The tests make others with all compressions, with filters for machine code, without fragments, with nothing packed, and with 9,000 names in a folder, where `mksquashfs` is installed. Images of versions 1 to 3 are made up: only a superblock.

## Identification
`hsqs` at 0, `STRUCTURE`: version 4.0, a block of 4 KiB to 1 MiB whose size and logarithm agree, and tables in their order inside of the size. `sqsh` is the same number from a computer with the other byte order, which only versions 1 to 3 have.
In a hunt, the list of the table of owners has to lead to a place between the directories and itself, too. The size is in the superblock, so the end is exact. `mksquashfs` fills the image up to a multiple of 4 KiB behind it, which doesn't belong to it.

## Structures
Superblock, 96 bytes, little-endian: inodes (4, 4), time (8, 4), size of a block (12, 4), fragments (16, 4), compression (20, 2: gzip, lzma, lzo, xz, lz4, zstd from 1 on), logarithm of the block (22, 2), flags (24, 2), owners (26, 2), version (28, 2 and 30, 2), root's inode (32, 8), size (40, 8), and the places of the
tables, 8 bytes each: owners (48), attributes (56), inodes (64), directories (72), fragments (80), export (88). `ff` in all bytes is a table that isn't there.

- **A block of a table** has a head of 2 bytes: 15 bits for its length, and bit 15 if it isn't packed. It unpacks to 8,192 bytes, but for the last one. A reference to something in it is the place of the block, counted from the start of its table, and 16 bits for the place in it.
- **Owners, fragments and lists of attributes** are found through a list of 8 bytes for each block, which isn't packed. The table's place in the superblock is that of the list.
- **Inode:** type (2), permissions (2), owner and group (2 each, places in the table), time (4), number (4). Then by type: 1 directory, 2 file, 3 link, 4 and 5 devices, 6 fifo, 7 socket, and 8 to 14 the same with more fields, among them attributes.
- **File:** its first block, a fragment (`ffffffff` for none) and the place in it, its size, and 4 bytes for each block: its length, 0 for a hole, and bit 24 if it isn't packed. The blocks lie one after another.
- **Directory:** runs of up to 256 names. The head has their number less 1, the block of their inodes and a first number (4 each). A name has the place in the block, the difference to that number, a type, and its length less 1 (2 each). The size in the inode is 3 more than what there is.
- **Attributes:** a kind (2: 0 `user.`, 1 `trusted.`, 2 `security.`; bit 8: the value is elsewhere, and here is a reference), length and name, length (4) and value.
- **Compressions:** gzip is a zlib stream, lzma the old format with 13 bytes in front, xz a whole `.xz` file, lz4 and lzo a bare block, zstd a frame.

## What the parser says
Root: `{version, compression, block_size, inodes, fragments, size, crtime}`. The entries are in spec/disks.md. The bytes of a file are a mapped source: only the blocks that are read are unpacked. The tables are one, too, called `tables`.

- A second name of a file is a `hardlink`, with the same words as in tar.
- A damaged inode, list of blocks, owner or attribute is an error on its entry. A damaged directory is one of the root, and what it has before the damage is given.
- An image that is cut has lost its tables, which are behind the files: `truncated`, and no entries.

## Not done
Versions 1 to 3 (yannt-lfp3.48), and images whose maker changed the mark or the compression. The options of the compression and the table for NFS are not shown.
