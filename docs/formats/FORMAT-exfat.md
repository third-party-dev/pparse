# FORMAT: exFAT

Status: complete   Updated: 2026-12-29
(complete = names and bytes are the same as those of Sleuthkit, and `fsck.exfat` finds nothing wrong with what the tests make)
Blocked: none
Producer(s): cameras, phones, memory cards from 64 GB on        Extensions: none of its own (`.img`)        Issue: yannt-lfp3.8

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| Microsoft, "exFAT file system specification" 1.00 (learn.microsoft.com) | official | all of it | facts only |
| exfatprogs 1.3.2 (`mkfs.exfat`, `fsck.exfat`, `dump.exfat`) | seen | checksums, the bitmap, sizes of directories | `python/tests/test_exfat.py` |
| Sleuthkit (`fls`, `icat`) | seen | names, and bytes of files in a row and in pieces | the same |

## Samples
`fixtures/disks/exfat.img`, made by `fixtures/generators/exfat.py`. The tests make others with it, and empty ones with `mkfs.exfat` where it is installed.

## Identification
`EXFAT   ` at 3, `STRUCTURE`: 53 zeros where FAT has its numbers, `55 aa` at 510, sectors of 512 to 4096 bytes, one or two tables, and a table and clusters that lie inside of the volume, one behind the other.
In a hunt, the table has to begin with `f8 ff ff ff ff ff ff ff`, too. That tells the first boot region from its copy, 12 sectors later. The boot sector says how long the volume is.

## Structures
Boot sector, little-endian: length in sectors (72, 8), first sector of the table (80, 4) and its length (84, 4), first sector of the clusters (88, 4), number of clusters (92, 4), cluster of the root (96, 4), serial number (100, 4), revision (104, 2), flags (106, 2: bit 1 is "dirty"), sectors and clusters as
powers of 2 (108, 109), number of tables (110). The boot region has 12 sectors; the last one is full of the checksum of the 11 before it, without the bytes 106, 107 and 112. A copy follows.

- **Table:** 32 bits for each cluster: the next one, `ffffffff` for the end, `fffffff7` for a bad one. Cluster 2 is the first.
- **Entries** have 32 bytes. Bit 7 of the first says "in use". In the root: `81` the bitmap, `82` the table of capitals, `83` the label, `a0` a GUID. `00` is the end.
- **A file** is a set: `85` (number of entries that follow, checksum, attributes, times with their zones), `c0` (flags, length of the name, valid length at 8, first cluster at 20, length at 24), and up to 17 of `c1` with 15 letters each. Bit 1 of the flags in `c0`: the clusters lie in a row, and the table says nothing of them.
- **Zone:** bit 7 says that it is there, and the other 7 are quarters of an hour east of UTC.

## What the parser says
Root: `{variant, uuid, sector_size, block_size, blocks, size, state, copy, label, guid, bitmap, free_areas, free}`. `copy` compares the two boot regions. `bitmap` is `right` if as many clusters are in use in it as files, directories and tables have, and `differs` otherwise, as after a computer lost its power. It is not compared for more than
2^27 clusters. The entries and areas are in spec/disks.md.

- What lies behind the valid length is given as zeros, never as the old bytes on the disk.
- **Deleted files** are listed if all their entries are left and fit the checksum. They have no bytes: the first cluster is in `inode`, but nobody knows whether another file has it by now.
- A set with a wrong checksum, or without all of its entries, is an error on the file, and what it says is given.
- TexFAT, with two tables, and other revisions are `unsupported`: the root is given and nothing below it.

## Not done
The copy of the boot region is not used if the first one is damaged. The checksum of the table of capitals and the hashes of names are not checked. Entries of makers (`e0`, `e1`) are passed over.
