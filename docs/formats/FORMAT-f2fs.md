# FORMAT: F2FS

Status: complete for what Linux 6.18 reads without a key   Updated: 2026-12-30
(complete = names, permissions, times and bytes are those that were put in, for plain, sparse, inline and compressed files)
Blocked: none
Producer(s): Linux, `mkfs.f2fs` with `sload.f2fs`; `userdata` of most Android devices        Extensions: `.f2fs`, mostly `.img`        Issue: yannt-lfp3.38

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| Linux 6.18, `include/linux/f2fs_fs.h`, `fs/f2fs` (`super.c`, `checkpoint.c`, `node.c`, `data.c`, `dir.c`, `hash.c`, `inline.c`, `xattr.c`, `compress.c`, `recovery.c`) | source | all structures | facts only |
| f2fs-tools 1.16.0 (`mkfs.f2fs`, `sload.f2fs`, `fsck.f2fs`) | seen | plain images, and a check of our own ones | `python/tests/test_f2fs.py` |
| f2fs-tools 1.14 of Android, built with LZ4 | seen | compressed files, also with released blocks | compared once by hand |

No image of a real device was looked at, and none that Linux itself has written. The generator writes what the tools can't: see below.

## Samples
`fixtures/disks/f2fs.simg`, made by `fixtures/generators/f2fs.py`. The smallest file system has 36 MB for the tools, so it is a sparse image. `fsck.f2fs` finds nothing wrong with the images of this script but those with a longer checkpoint, with blocks of 16 KiB, encrypted, or damaged ones, for which it wasn't asked.

## Identification
`10 20 f5 f2` at 1024, `STRUCTURE`: a block of 4 to 64 KiB, segments of 512 blocks, and areas that follow each other without a gap. In a hunt, the checksum has to be right, if there is one, and one of the checkpoints as well. The copy of the superblock in the second block is found if the first one is damaged. The size is in the superblock, so the end is exact.

A partition with metadata encryption, as devices that came with Android 11 or later have it for `userdata`, isn't recognized by anybody without the key: its superblock is encrypted as well.

## Structures
All numbers are little-endian. A block is B bytes, and a segment 512 blocks. Numbers of blocks count from the start of the file system.

| Area | Segments | Has |
| --- | --- | --- |
| superblock | 1 | the superblock at 1024, and its copy one block later |
| checkpoints (CP) | 2 | one in each |
| table of segments (SIT) | 2 * n | two versions of each block: 74 bytes for each segment |
| table of nodes (NAT) | 2 * n | two versions of each block: 9 bytes for each node |
| summaries (SSA) | n | to whom a block belongs; the parser doesn't need them |
| main | n | nodes and files |

**Superblock**, 3072 bytes: mark (0, 4), version (4, 2 and 2), logarithms of the sector (8, 4), of sectors in a block (12, 4), of the block (16, 4) and of blocks in a segment (20, 4), segments in a section (24, 4), sections in a zone (28, 4), place of the checksum (32, 4), blocks (36, 8), sections (44, 4), segments (48, 4), and of each area: CP (52, 4), SIT (56, 4), NAT (60, 4), SSA (64, 4), main (68, 4). First blocks: segment 0 (72, 4), CP (76, 4), SIT (80, 4), NAT (84, 4), SSA (88, 4), main (92, 4).
Numbers of the root (96, 4: 3), and of the inodes for nodes (100, 4: 1) and for tables (104, 4: 2), UUID (108, 16), label in UTF-16 (124, 1024), more blocks of a checkpoint (1664, 4), features (2180, 4), eight devices with path (64) and segments (4) from 2201 on, checksum (3068, 4).
All checksums are CRC-32 with the start `10 20 f5 f2` and without an inversion.

**Checkpoint:** a block that is there twice, as the first and the last of its pack; the pack counts if both have the right checksum and the same version. The pack with the higher version is the current one. Version (0, 8), next segments for nodes (36, 8 * 4) and where in them (68, 8 * 2), the same for files (84 and 116), flags (132, 4), blocks of the pack (136, 4), where the summaries begin (140, 4), bytes of the two bitmaps (156 and 160, 4), place of the checksum (164, 4), the bitmaps from 192 on: that of the SIT, then that of the NAT.
With more blocks in a checkpoint, that of the SIT is in those, and that of the NAT at 192. With the flag 0x400, they are behind 4 bytes, and that of the NAT is first. A bit that is set means that the second version of that block counts. The first bit of a byte is its highest.

- **Newest entries:** some of the tables' entries are only in the summaries of the pack: a number (2), then number (4) and entry (9) of nodes, and number (4) and entry (74) of segments. With the flag 0x4 both lists are at the start of the first summary block, else at the end of the summary for hot and for cold data.
- **Entry of a node:** version (0, 1), its inode (1, 4), its block (5, 4).
- **Entry of a segment:** the blocks in use and its kind (0, 2), a bit for each block (2, 64), time (66, 8).

**Node:** a block that ends with 24 bytes: number (4), inode (4), place in the file and flags (4: bit 1 written by fsync, bit 2 new name, from bit 3 on the place), version of the checkpoint (8), next node of its log (4).

- **Inode**, place 0: mode (0, 2), advice (2, 1: bit 2 encrypted, bit 3 encrypted name, bit 4 blocks behind the end), inline flags (3, 1), owner (4, 4), group (8, 4), links (12, 4), size (16, 8), blocks (24, 8), times (32, 40, 48, 8 each) and nanoseconds (56, 60, 64, 4 each), node of attributes (76, 4), flags (80, 4), parent (84, 4), length of the name (88, 4), name (92, 255). From 360 on are addresses, and at the end, before the footer, the numbers of five nodes (4 each).
- **More of an inode** (inline flag 0x20), in place of the first addresses: its length (360, 2), room for attributes in words (362, 2), project (364, 4), checksum (368, 4), time of creation (372, 8) and nanoseconds (380, 4), saved blocks (384, 8), algorithm (392, 1), logarithm of a cluster (393, 1), flags of the compression (394, 2).
- **Addresses:** of 4 bytes. 0 and `ff ff ff ff` are holes. Behind those of the inode come two nodes with addresses, two with numbers of such nodes, and one with numbers of these. In a compressed file, an inode and a node only have whole clusters.
- **Inline flags:** 0x1 attributes at the end of the addresses, in 200 bytes or as the inode says; 0x2 the file, and 0x4 names, 4 bytes behind the start of the addresses.
- **Attributes:** in the inode and then on in a node; 24 bytes, then index (1), length of the name (1) and of the value (2), name and value, padded to 4.
- **Directory:** blocks with n = 8 * B / 153 places (214 for 4096): a bit for each, some padding, n times 11 bytes (hash (4), inode (4), length of the name (2), type (1)), and n times 8 bytes for names. A longer name takes more places. In an inode it is the same with fewer. The hash says which block has a name; the parser reads all.
- **Compressed files:** a cluster of 4 to 256 blocks begins with the address `fe ff ff ff` if it is packed. Its other addresses are the packed blocks: the length (4), a checksum (4), 16 bytes, then bare LZO, LZ4, zstd or LZO-RLE (0 to 3).
- **After the checkpoint:** nodes with the version of the checkpoint, and its checksum in the high half, are a chain that begins at the next free block for warm nodes. Those of an inode count up to its last one with the flag of fsync.

## What the parser says
In spec/disks.md. A second name of a file is a `hardlink`, as in tar.

- A damaged checkpoint is an error of the root: the other one is used, which may be older.
- `free` areas are what neither the table of segments nor a file after the checkpoint uses. In them, a hunt finds what was deleted.
- An inode with a wrong checksum gives an error, and its file is listed as it is.

## Not done
Other devices given beside the image. Checksums of clusters aren't compared. Files that were deleted while they were open, and the inodes for quotas, aren't listed. Encrypted names and files aren't decrypted.
