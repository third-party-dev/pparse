# FORMAT: Android super partition

Status: complete for reading, from the sources and our own images   Updated: 2026-12-30
Blocked: nothing was compared with `lpdump` or `lpunpack`: neither was at hand
Producer(s): the build of Android since version 10 (`lpmake`), and devices that change it with an update        Extensions: none of its own (`super.img`)        Issue: yannt-lfp3.36

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| Android, `system/core/fs_mgr/liblp` (`metadata_format.h`, `reader.cpp`, `images.cpp`, `utility.cpp`) | source | all of it | facts only |

## Samples
`fixtures/disks/super.img`, and `super-two.img` with `super-two.1.img`, by `fixtures/generators/android_super.py`. No firmware of a vendor was looked at.

## Identification
`gDla` and the length 52, at 4096; for an image without partitions at 0. A hunt also wants a header and a table with right checksums (SHA-256). The table has the size of the partition, so the end is exact.

## Structures
All little-endian, sectors have 512 bytes.

- 4,096 bytes that are free. Then the **geometry**, twice, in 4,096 bytes each: `gDla` (0), length (4, 4), SHA-256 of these 52 bytes (8, 32), longest table (40, 4), slots (44, 4), size of a block (48, 4).
- A table for each slot, each with room for the longest one. Then the same again, as a copy.
- **Table:** `0PLA` (0), version 10 (4, 2) and its second number (6, 2), length of this header (8, 4: 128, or 256 since 10.2), SHA-256 of the header (12, 32), length of the lists (44, 4) and their SHA-256 (48, 32), then place, number and size of the entries of four lists (80, 12 each), flags (128, 4: bit 0 is Virtual A/B).
- **Partition** (52): name (0, 36), attributes (36, 4: 1 read only, 2 the name gets the letter of the slot, 4 updated, 8 disabled), first extent (40, 4), number of them (44, 4), group (48, 4).
- **Extent** (24): sectors (0, 8), kind (8, 4: 0 a place, 1 zeros), first sector (12, 8), device (20, 4).
- **Group** (48): name (0, 36), flags (36, 4), most bytes (40, 8).
- **Device** (64): first sector for partitions (0, 8), alignment (8, 4 and 12, 4), size (16, 8), name (24, 36), flags (60, 4).

An image without partitions is the geometry once, at 0, and one table at 4096.

## What the parser says
See spec/disks.md. If a copy is damaged, the other one is read, and an error says so. If the two copies are both right and differ, as after a power failure, the first one counts, as in Android.

## Not done
Snapshots of Virtual A/B (`-cow`) aren't applied. In a hunt, partitions on several devices aren't put together.
