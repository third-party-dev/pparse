# FORMAT: JFFS2

Status: complete for reading   Updated: 2026-12-30
(complete = names, owners, permissions, times and bytes are those of the folder that `mkfs.jffs2` got, in both byte orders)
Blocked: none
Producer(s): Linux since 2.4.10, `mkfs.jffs2`; routers and other small devices with NOR or NAND flash        Extensions: `.jffs2`        Issue: yannt-lfp3.28

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| Linux, `include/uapi/linux/jffs2.h` | source | the nodes | facts only |
| U-Boot, `fs/jffs2` | source | rtime, the arithmetic code "rubin" with its own chances | facts only |
| Linux, `fs/jffs2/compr_rubin.c`, as a web search quoted it | described | the fixed chances of `rubinmips` | not compared with a file |
| mtd-utils, a patch of 2021 for `jffs2reader` (linux-mtd, 089464) | described | LZMA of OpenWrt has the number 8, no header, and lc, lp and pb are 0 | not compared with a file |
| mtd-utils 2.3.0 (`mkfs.jffs2`, `sumtool`) | seen | everything but what comes from later changes | `python/tests/test_jffs2.py` |

## Samples
`fixtures/flash/used.jffs2`, written node by node by `fixtures/generators/jffs2.py`, with every compression and with files that were changed. `mkfs.jffs2` can only do zlib, rtime and LZO, so both kinds of rubin and LZMA were only read from our own encoders. No dump of a real device was looked at.

## Identification
There is no superblock. The first bytes are those of any node: `85 19` (`19 85` on a device with the other byte order), a kind, the length, and a checksum of these 8 bytes. That is `STRUCTURE`: 32 bits of checksum.
In a hunt, a name or an inode with right checksums has to follow, or a second header. The size isn't written anywhere. The end is that of the erase block with the last node, if all behind that node is `ff`. The judge sees 200 KB, so a larger one is `likely`. Every node could be the first one, so a hunt doesn't look for JFFS2 between the files of one (evidence `anywhere`).

## Structures
Nodes begin at multiples of 4. The head has 12 bytes: `1985` (0, 2), kind (2, 2), length (4, 4), CRC-32 of these (8, 4). None of the checksums has the usual inversions. Bit 13 of the kind is erased when a node no longer counts, and the checksum is the one from before.

- **Name** (`e001`): folder (12, 4), version (16, 4), inode (20, 4; 0 takes the name away), time (24, 4), length (28, 1), type (29, 1), checksums of the node and of the name (32 and 36), name (40).
- **Inode** (`e002`): number (12, 4), version (16, 4), mode (20, 4), owner and group (24 and 26, 2 each), size (28, 4), times (32, 36, 40: access, change of the bytes, change), then a piece of the file: where it begins (44, 4), its length packed and unpacked (48 and 52), compression (56, 1), checksums of the piece and of the node (60 and 64), and the piece (68).
- **Attribute** (`e008`): number (12), version (16), what its name begins with (20, 1), lengths of name and value (21, 1 and 22, 2), checksums (24, 28), name, a zero, value. **What gives it to an inode** (`e009`): inode, attribute, a number that counts up and is odd if it takes it away.
- **Marks:** `2003` at the beginning of each erased block on NOR, `2004` to fill up, `2006` a list of the nodes of the block at its end. They tell how large an erase block is.
- **Compressions:** 0 none, 1 zeros, 2 rtime, 3 rubinmips, 5 dynrubin, 6 zlib, 7 LZO, 8 LZMA (OpenWrt).

A file is all of its pieces, the highest version on top. The inode with the highest version has the size, the owner and so on. The inode 1 is the root, and may have no node.

## What the parser says
Root: `{byte_order, erase_size, records, damaged}`. The rest is in spec/disks.md. All of the image is read first, a node at a time, and the names in a folder come in the order of their bytes.

- A node with a wrong checksum doesn't count, as in Linux. Then an older one is shown, and the root has an error. After a power failure that is so for the last node, too.
- 1 MiB that is neither empty nor a node ends the file system. At most 1,048,576 nodes are read.

## Not done
Names that were deleted aren't shown, though many are still there. Nodes with the mark `1984` of the first versions.
