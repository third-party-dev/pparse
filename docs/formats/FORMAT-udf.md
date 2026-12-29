# FORMAT: UDF

Status: complete   Updated: 2026-12-29
(complete = files and bytes are the same as those of libudfread for revisions 1.02, 2.01, 2.50 and 2.60, and as those of 7-Zip for a disc of genisoimage)
Blocked: none
Producer(s): genisoimage, mkudffs, Windows, programs that write DVDs and Blu-ray discs        Extensions: `.iso`, `.udf`, `.img`        Issue: yannt-lfp3.12

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| ECMA-167 3rd edition, OSTA UDF 1.02 to 2.60 | official | everything | from memory: the texts were not read for this. What counts as evidence is what the programs below write and read |
| mkudffs 2.3, udfinfo 2.3 | programs | descriptors, partitions, sizes of blocks | run, not read |
| libudfread 1.2.0 | library | directories, extents, metadata partitions, with blocks of 2,048 bytes | called by the tests |
| 7-Zip 26.00 | program | physical partitions | refuses volumes with links, devices, extents with 20 bytes, or deleted names |
| genisoimage 1.1.11 | program | bridge discs, 1.02 | run |

## Samples
`fixtures/disks/tiny.udf`, made by `fixtures/generators/udf.py`, which can write all four kinds of partitions and each size of a block. No disc that was sold was looked at.

## Identification
`BEA01` at 32,769 with `NSR02` or `NSR03` behind it, one mark in each 2,048 bytes, or in each block if blocks are larger. On a **bridge disc**, the descriptors of ISO 9660 come first. It is UDF only if there is an anchor, too: otherwise ISO 9660 is all that can be read.
`STRUCTURE`, and supersedes `iso9660`, `mbr` and `gpt`. In a hunt, the judge follows the anchor to the descriptors, and the length is that up to the end of the last partition. An anchor right behind that belongs to it, too.

## Structures
Every descriptor begins with a **tag** of 16 bytes: kind (2), version (2), a sum of the tag (1), a CRC of what follows (2, polynomial 0x1021) with its length (2), and the block that it is in (4).

1. The **anchor** in block 256, in the last one, or 256 blocks before that, says where the volume descriptors are, and their reserve. The size of a block isn't written anywhere before: the right one is that for which the anchor names its own block.
2. The **volume descriptors**: name and time (1), where each partition begins (5), and the logical volume (6) with the size of a block, the revision and the partition maps. Of two of the same kind, the one with the higher number counts.
3. **Partition maps** say how a block number leads to the disk:

| Kind | Block N is |
| --- | --- |
| physical | the first block of the partition + N |
| virtual, for discs that are written once | entry N of a table (VAT), whose file entry is the last block of the disc |
| sparable, for discs that wear out | the same as physical, but for packets that a table lists with their new place on the disk |
| metadata, from 2.50 on | block N of a file, which has a mirror |

4. The **file set** (256) leads to the root directory, and each name in a directory (257) to a **file entry** (261, or 266 with the time of creation and streams). Names are in Latin-1 or in UTF-16, as their first byte says.
5. The bytes are in **extents** with 8, 16 or 20 bytes, or in the entry itself. The two highest bits of a length say what it is: 0 written, 1 reserved, 2 a hole, 3 more extents.

## What the parser says
The names are in spec/disks.md. `variant` is the revision, `partitions` has the kinds of the maps, and `state` is that of the last integrity descriptor: a disc with a VAT is always `dirty`, since it can go on.

- If the descriptors are damaged, their reserve is read, and that is said. The same goes for the metadata file and its mirror.
- A time without a zone is text.
- Of a deleted name, the entry is given if its blocks belong to nobody else now.
- On discs that are written once (strategy 4096), an entry can have a newer one behind it, which counts.
- What only the ISO 9660 half of a bridge disc uses, such as its path tables, is in areas of the kind `free`.

## Open points
- Where the new place of a sparable packet counts from: from the start of the disk, as in Linux. udfinfo 2.3 reads it otherwise and doesn't find the file set of our sample.
- libudfread takes a block with more extents from the physical partition, even if the extent names the metadata partition. The parser goes by the extent, as Linux does.

## Not done
Volumes on several disks. Extended attributes other than device numbers. Older sessions of a disc with a VAT. Encrypted discs: their files are there, but not readable.
