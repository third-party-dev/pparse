# FORMAT: LogFS

Status: only the superblock   Updated: 2026-12-30
Blocked: no image and no device that used it is known
Producer(s): Linux 2.6.34 (2010) to 4.9, `mkfs.logfs`        Extensions: none        Issue: yannt-lfp3.30

## Why its files are not read
Linux removed it in 4.10 as "unmaintained for years and seemingly unused". A search found no product that used it, no image, and no copy of `mkfs.logfs` in a distribution of today. So there is nothing that a parser could be compared with. `pparse parse` gives the numbers of the superblock and the error `unsupported`, and a hunt says where the file system ends. The checksum isn't compared, since no example shows how it is made.
If a real image turns up, that is the reason to write one.

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| Linux, `fs/logfs/logfs_abi.h` (blob ae960519c54a) | source | the superblock | facts only |
| Commit "logfs: remove from tree" (1d0fd57a50aa) | source | why it is gone | |

## The superblock
256 bytes, big-endian. First the head of a segment, 24 bytes: checksum (0, 4), zeros (4, 2), kind (6, 1; 1 is a superblock), level (7, 1), number (8, 4), and how often it was erased (12, 4 and 16, 8).
Then the mark `7a 3a 8e 5c b9 d5 bf 67` (24), checksum of what follows (32, 4), levels (36, 3), logarithms of a segment (39, 1), of a block (40, 1) and of a write (41, 1), zeros (42, 6), size (48, 8), size of a segment (56, 4), bits for features (from 64 on, 8 each).
The patches of 2009, before it was in Linux, had the mark `b2 1f 20 5a c9 7e 81 68`, which isn't looked for.
