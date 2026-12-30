# FORMAT: EROFS

Status: complete for what Linux 6.18 reads   Updated: 2026-12-30
(complete = names, permissions, times and bytes are the same as those of `fsck.erofs --extract`, for every layout and compression)
Blocked: none
Producer(s): `mkfs.erofs`; system partitions of Android, APEX files, images of containers        Extensions: `.erofs`, mostly `.img`        Issue: yannt-lfp3.37

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| Linux 6.18, `fs/erofs` (`erofs_fs.h`, `zmap.c`, `data.c`, `inode.c`, `xattr.c`, `super.c`) | source | all structures | facts only |
| Linux 6.12, `fs/erofs/decompressor.c`, and erofs-utils 1.9, `lib/zmap.c`, `lib/decompress.c` | source | zeros before the data, clusters that aren't packed | facts only |
| erofs-utils 1.9 (`mkfs.erofs`, `fsck.erofs`, `dump.erofs`) | seen | everything below but images from before 2020 | `python/tests/test_erofs.py` |

No image of a real device was looked at.

## Samples
`fixtures/disks/erofs.img`, `erofs-lz4.img` and `erofs-lzma.img`, made by `fixtures/generators/erofs.py`. The tests make others with every layout and compression, where `mkfs.erofs` is installed. Once, 19,858 files of a folder of 450 MB were compared, too.

`fsck.erofs` 1.9 is wrong itself in some cases, where only the source of the image counts: a file of zeros in chunks comes out empty, and the end of a file whose inode is in the metabox is taken from the disk. `mkfs.erofs` 1.9 writes some images that are damaged: with `-Ededupe` and small files, numbers of inodes that aren't there; with `-Eztailpacking` and `-C65536`, 8 of those 19,858 files, all PNG, had a wrong end, which `fsck.erofs` gives in the same way.

## Identification
`e2 e1 f5 e0` at 1024, `STRUCTURE`: a block of 512 bytes to 64 KiB, and numbers of blocks and inodes that aren't 0. In a hunt, the checksum has to be right, if there is one, and the root has to be a directory. The size is in the superblock, so the end is exact.

## Structures
All numbers are little-endian. *up(n)* is the next multiple of n.

**Superblock**, 128 bytes and 16 more for each extension: mark (0, 4), checksum (4, 4), features that can be ignored (8, 4), logarithm of the block (12, 1), extensions (13, 1), root (14, 2), inodes (16, 8), time (24, 8) and nanoseconds (32, 4) for short inodes, blocks (36, 4), first block of inodes (40, 4) and of shared attributes (44, 4), UUID (48, 16), label (64, 16), features that have to be known
(80, 4), compressions as bits (84, 2: LZ4, LZMA, deflate, zstd), other devices (86, 2) and where they are, in units of 128 bytes (88, 2), beginnings of names of attributes (91, 1) and their place / 4 (92, 4), packed file (96, 8), seconds to add for the time of creation (108, 4), root with 48 bits (112, 8), metabox (128, 8).
The checksum is CRC-32C without the inversion at its end, over the block from the superblock on, with zeros in its place.

| Bit | Feature | Means |
| --- | --- | --- |
| 0 | `zero-padding` | a cluster has its zeros in front of its data |
| 1 | `big-clusters` | clusters of several blocks, and a configuration for each compression behind the superblock |
| 2 | `chunks` | files in chunks |
| 3 | `devices` | other devices, or two compressions in one file |
| 4 | `tail-packing` | the last cluster of a file is behind its index |
| 5 | `fragments` | parts of files are in the packed file, or extents share clusters |
| 6 | `xattr-prefixes` | long beginnings of names |
| 7 | `48-bit` | more blocks, and indexes of extents |
| 8 | `metabox` | inodes in a file of their own, which can be packed |

- **Inode** number n is at 32 * n behind the first block of inodes, or in the metabox if bit 63 is set. Format (0, 2: bit 0 long, bits 1 to 3 the layout, bit 4 one link), attributes (2, 2), mode (4, 2), links or the high bits of the first block (6, 2), size (8, 4 or 8), first block, device or kind of chunks (16, 4). A short one has 32 bytes, with the seconds after the time of the superblock (12, 4), owner (24, 2) and group (26, 2);
  a long one has 64, with owner (24, 4), group (28, 4), time (32, 8), nanoseconds (40, 4) and links (44, 4).
- **Attributes**, 12 + 4 * (n - 1) bytes behind the inode: a filter (4), the number of shared ones (1), 7 bytes, their places / 4 (4 each), then those that are only here. Each has the length of the name (1), an index (1) for its beginning, or with bit 7 the number of a long one, the length of the value (2), name and value, up(4).
- **Directory:** blocks that each begin with 12 bytes for each name: inode (8), place of the name (2), type (1). The first place says how many there are.
- **Layouts:** 0 whole blocks; 2 the same, but the rest is behind the inode; 4 chunks; 1 and 3 packed, with a full or a compact index.
- **Chunks:** the logarithm of the chunk less that of the block (bits 0 to 4), 8 bytes for each instead of 4 (bit 5), 48 bits (bit 6). The list is behind the inode: the first block, and with 8 bytes also its high bits (0, 2) and the device (2, 2). All bits set are a hole.
- **Index** of a packed file, up(8) behind the attributes: place in the packed file (0, 4) or length of the end behind the index (2, 2), advice (4, 2), compressions (6, 1), logarithm of a logical cluster less that of the block (7, 1). With bit 63 of all of it, the file is in the packed file, at the other bits.
  - *Full:* 8 bytes later, for each logical cluster its kind (0, 2 bits: 0 not packed, 1 and 3 packed in the first or second way, 2 nothing begins here), where the extent begins in it (2, 2) and its first block (4, 4), or how far it is back (4, 2). With bit 11, that is the number of blocks instead, and the distance is 1.
  - *Compact:* groups of 2 in 8 bytes or of 16 in 32 bytes, whose last 4 bytes are the first block. The rest is 16 or 14 bits for each: a number, and 2 bits for the kind. The blocks of a group are added up. Groups of 16 begin where 32 divides the place.
  - *Extents* (bit 0 of the advice of a full index): 4, 8, 16 or 32 bytes for each: length on the disk (22 bits), the compression plus 1 (from bit 28 on), place in bytes, and first byte in the file. Of 4 and 8 bytes there is one for each logical cluster.
- **Clusters:** an extent unpacks to at most 12 MiB. Its data begins behind the zeros, which can be more than a block. If it isn't packed, the bytes can be rotated so that they are at the same place in a block as in the file. LZ4 is a bare block, deflate a bare stream, zstd a frame, and LZMA is MicroLZMA: the first byte of the stream, which would be 0, is the inverse of the byte with its properties, there is no mark at the end, and the size of the dictionary is in the configuration.

## What the parser says
In spec/disks.md. The number of an inode is that of the directory, also with bit 63. A second name of a file is a `hardlink`, as in tar.

- A damaged index is an error of its file, or of the bytes from there on if it is only found when they are read.
- An image that is cut has the error `truncated`, and what is there is read. The inodes are mostly in front.
- Directories are read up to 64 times the size of the disk, and one is left after 16 damaged blocks.

## Not done
Other devices given beside the image. The filter of the attributes and the window sizes of the compressions aren't shown.
