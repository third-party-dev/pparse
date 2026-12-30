# FORMAT: UBIFS

Status: complete for reading, without decryption   Updated: 2026-12-30
(complete = names, owners, permissions, times and bytes are those of the folder that `mkfs.ubifs` got, for all four compressions)
Blocked: none
Producer(s): Linux since 2.6.27, `mkfs.ubifs`; firmware of devices with NAND flash        Extensions: `.ubifs`        Issue: yannt-lfp3.27

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| U-Boot, `fs/ubifs/ubifs-media.h` and the code beside it | source | the nodes, the order of keys, the log | facts only |
| mtd-utils 2.3.0 (`mkfs.ubifs`, `ubinize`) | seen | everything but the journal, encryption and signatures | `python/tests/test_ubifs.py` |

## Samples
`fixtures/flash/journal.ubifs`, written node by node by `fixtures/generators/ubifs.py`, since `mkfs.ubifs` leaves no journal behind. The tests make others with `mkfs.ubifs`, where it is installed. No dump of a real device was looked at, and none that Linux itself wrote to.

## Identification
`31 18 10 06` at 0 in a node of the kind 6 with 4,096 bytes, `STRUCTURE`: sizes that can be. The parser wants its checksum to be right.
In a hunt, one of the next two erase blocks has to begin with a master node, too. The size is in the superblock, so the end is exact. On a chip with UBI, the blocks lie apart, and the volume of UBI is the finding.

## Structures
Everything is a **node** at a multiple of 8, little-endian. Its head has 24 bytes: mark (0, 4), CRC-32 of what follows (4, 4; without the last inversion), a number that counts up with each node (8, 8), length (16, 4), kind (20, 1), and whether it belongs to the next one (21, 1: 1 it does, 2 it is the last of them).

An erase block isn't written again before all of it is erased. So a node is never changed: a newer one is written elsewhere.

- **A key** has 8 bytes: the inode (32 bits), what of it (3 bits: 0 the inode, 1 data, 2 a name, 3 an attribute), and the number of the block or a hash of the name (29 bits). Two names can have the same key.
- **Block 0: the superblock** (kind 6): flags (28, 4), size of the smallest write (32, 4), of an erase block (36, 4), their number (40, 4), blocks of the log (56, 4), version (80, 4), compression (84, 2: none, lzo, zlib, zstd), UUID (108, 16).
- **Blocks 1 and 2: the master node** (7), the same in both: number of the commit (32, 8), flags (40, 4; bit 0: in use), the block of the log (44, 4), and the root of the index (48, block, place and length, 4 each). A new one is written behind the last one.
- **The log**, from block 3 on: a start (10) with the number of the commit (24, 8), then a reference (8) for each block that got new nodes since: the block (24, 4) and the place in it (28, 4).
- **Index** (9): number of branches (24, 2), level (26, 2), and for each branch a place (block, place, length) and a key. With signatures, a hash follows. On level 0 a branch leads to a node of a file.
- **Inode** (0): key (24), size (48, 8), times (56, 64, 72; nanoseconds from 80 on), names (92, 4), owner, group, mode, flags (96, 100, 104, 108), length of its data (112, 4), and from 160 on the target of a link, the number of a device or the value of an attribute.
- **Data** (1): key, unpacked length (40, 4), compression (44, 2), and the bytes from 48 on: up to 4,096. A block without a node is a hole. LZO is a bare block, zlib is deflate without a head.
- **Name** (2) and **attribute** (3): key, inode (40, 8; 0 takes the name away), length (50, 2), name (56).
- **Cut** (4): inode (24, 4), old and new size (40 and 48, 8 each).

## What the parser says
Root: `{version, uuid, compression, block_size, erase_size, size, features, state, journal}`. The rest is in spec/disks.md.

- The newest master node with a right checksum counts, and its index is read once as a whole. Then the blocks that the log names are read: what is in them is newer than the index. Nodes that belong together count only if the last of them is there. A size that wasn't written any more is that of the data.
- If the index is damaged, or both master nodes, all blocks are read, and for each key the node with the highest number counts: an error of the root says so. Something that was deleted can come back that way, if the node that says so was erased.
- Of encrypted files there are the attributes with `encrypted: true`, and no bytes. Their names are the encrypted ones. Signatures aren't verified.

## Not done
Decryption, signatures, and the tables of free space, which nobody needs for reading. Files that were open while they were deleted (orphans) aren't shown.
