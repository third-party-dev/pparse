# FORMAT: FAT12, FAT16, FAT32

Status: complete   Updated: 2026-12-29
(complete = tree, bytes and free space are the same as those of mtools, for the three kinds)
Blocked: none
Producer(s): every camera, phone, stick and EFI firmware        Extensions: none of its own (`.img`)        Issue: yannt-lfp3.7

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| Microsoft, "FAT: General Overview of On-Disk Format" 1.03, and ECMA-107 | official | boot sector, tables, entries, long names | facts only |
| Linux, `Documentation/filesystems/vfat.rst` | official | long names, small letters in short names | facts only |
| mkfs.fat 4.2 and mtools 4.0.49 | seen | that a volume with the old size of a table at 0 is FAT32 however small it is; the free space | `python/tests/test_vfat.py` |

## Samples
`fixtures/disks/fat12.img` and `fat32.img`, made by `fixtures/generators/vfat.py`. The tests make others with it, and with `mkfs.fat` and `mcopy` where they are installed.

## Identification
`55 aa` at 510, `STRUCTURE`: sectors of 512 to 4096 bytes, clusters of a power of 2 of them, a reserved sector, 1 to 4 tables, the media byte `f0` or from `f8`, and room for at least one cluster. The words `FAT16` and so on in the boot sector are not looked at.
In a hunt, the first table has to begin with the media byte and ones, too. The boot sector says how long the volume is.

## Structures
Boot sector, little-endian: bytes of a sector (11, 2), sectors of a cluster (13, 1), reserved sectors (14, 2), number of tables (16, 1), entries of the root (17, 2), sectors (19, 2, or 32, 4), media (21, 1), sectors of a table (22, 2; FAT32: 0, and 36, 4). FAT32 has the first cluster of the root at 44 and the sector of the copy at 50.
Then come the tables, the root directory (not for FAT32), and the clusters, of which the first is number 2.

- **Kind:** FAT32 if the size of a table at 22 is 0. Otherwise FAT12 below 4,085 clusters, and FAT16 from there on.
- **Table:** a number of 12, 16 or 32 bits (of which 28 count) for each cluster: the next one, or the end from `ff8`, `fff8`, `0ffffff8` on. 0 is free. Row 1 has a bit that says whether the volume was closed.
- **Entry**, 32 bytes: name (8 + 3), attributes (11), small letters (12), hundredths of a second (13), times, first cluster (20 and 26), size (28). `e5` as the first byte is a deleted one, `00` is the end.
- **Long name:** entries with the attributes `0f` before that of the file, last part first, with 13 units of UTF-16 each and a checksum of the short name.

## What the parser says
Root: `{variant, label, uuid, sector_size, block_size, blocks, size, state, copy, free_areas, free}`. `copy` says whether the second boot sector of FAT32 is `right`, `differs` or is `cut`. The entries and areas are in spec/disks.md.

- **Short names keep their bytes**, since the disk doesn't say which code page they are in.
- **Deleted files** have the first letter only if there is a long name whose checksum fits; otherwise it is `_`. Their clusters are not given: the table doesn't have them any more, and that they lie in one piece is a guess.
- A cluster that is there twice, in one chain or in two, is an error on the file that comes later. A chain that ends too early or goes on too long is one, too. What comes before is given.
- What is `free` is what no file and no directory has. Clusters that the table calls used and nothing uses are in it.

## Not done
The second table is not compared with the first one, and on FAT32 the first one is read also where a flag says that another one counts. The free space that FSInfo states is not compared.
