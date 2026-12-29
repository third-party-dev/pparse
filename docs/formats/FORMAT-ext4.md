# FORMAT: ext2, ext3, ext4

Status: complete for files and directories   Updated: 2026-12-29
(complete = names, bytes and free space are the same as those of debugfs and dumpe2fs, for nine layouts)
Blocked: none
Producer(s): Linux, Android until about 2021        Extensions: none of its own (`.img`, `.ext4`)        Issue: yannt-lfp3.9, .10

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| Linux, `Documentation/filesystems/ext4/` | official | all structures | facts only |
| e2fsprogs 1.47.2 (mke2fs, debugfs, dumpe2fs, e2fsck) | seen | names of the features, checksums, bitmaps that were never written | `python/tests/test_ext4.py` |

## Samples
`fixtures/disks/ext4.img` and `ext2.img`, made by `fixtures/generators/ext4.py` with mke2fs and debugfs, without rights and without mounting. The tests make others, with 1, 2, 4 and 64 KiB blocks, `inline_data`, `bigalloc`, `meta_bg`, `uninit_bg` and without `filetype`.

## Identification
`53 ef` at 1080, `STRUCTURE`: the size of a block is 1 to 64 KiB, the sizes of inodes and descriptors are powers of 2, a group isn't larger than its bitmap, and the number of inodes is that of all groups together.
In a hunt, the second inode has to be a directory, too. That and the group number tell the first superblock from its copies. The superblock says how long the file system is.

## Structures
Superblock at 1024, 1,024 bytes, little-endian. The descriptors of the groups are in the block behind it, or with `meta_bg` in the groups that they are about. They lead to the bitmaps and to the table of inodes.

- **Variant**, as blkid decides it: ext4 if there is a feature that ext3 doesn't have, otherwise ext3 if there is a journal, otherwise ext2.
- **Copies** of the superblock are in the groups 0, 1 and the powers of 3, 5 and 7 (`sparse_super`), in two groups (`sparse_super2`), or in all.
- **Inode:** 128 bytes, and more behind them, of which `extra_isize` says how many count. Times have 32 bits, and 2 more bits and the nanoseconds in the second part.
- **Blocks:** 12 numbers and three levels of lists, or a tree of extents (`0a f3`) of at most 5 levels. An extent of more than 32,768 blocks is reserved and was never written: it reads as zeros.
- **`inline_data`:** 60 bytes in the place of the block numbers, and the rest in the attribute `system.data` behind the inode.
- **Directories** are read one block after another. The index for large ones looks like an entry without a name, so it is stepped over.
- **Checksums** are CRC-32C with the UUID, or `checksum_seed`, as the start, then the number and generation of the inode. `uninit_bg` alone has CRC-16 for the descriptors.

## What the parser says
Root: `{variant, label, last_mounted, uuid, block_size, blocks, size, inodes, state, features, free_areas, free}`, and `superblock` (the block of the copy) or `unsupported` if they apply. `state` is `dirty` if errors were noted or the journal has to be replayed. `free` is what the bitmaps say. The entries are in spec/disks.md.

- **A wrong checksum is an error and not an end:** it is on the file for its inode or its map, and on the root for directories, descriptors and the superblock.
- A block that is there twice is an error on the file that comes later, but not with `shared_blocks`, which Android's images have.
- An incompatible feature that isn't known is `unsupported`. Others don't matter for reading.
- Encrypted files are listed with `encrypted`, and without bytes.
- The journal, the table of quotas and other files without a name are not listed.

## Not done
Attributes, deleted files and the journal: yannt-lfp3.10. The checksums of bitmaps and of the index of a directory are not checked.
