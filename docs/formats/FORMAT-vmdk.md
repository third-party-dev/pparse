# FORMAT: VMDK, disks of VMware

Status: complete, but for the formats of VMware's servers   Updated: 2026-12-29
(complete = the disk is the same as what `qemu-img convert -O raw` makes, for monolithicSparse, monolithicFlat, twoGbMaxExtentSparse, twoGbMaxExtentFlat, streamOptimized, and a chain of two images)
Blocked: none
Producer(s): VMware, VirtualBox, QEMU, every OVA file        Extensions: `.vmdk`        Issue: yannt-lfp3.15

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| `qemu-img` 10.2.1 | program | all kinds that it writes, and what `fixtures/generators/vmdk.py` writes as it reads it | compared with, byte for byte |
| VMware's "Virtual Disk Format 5.0" | from memory | names and offsets of the fields, markers, the header at the end | confirmed by `qemu-img`, which reads images made that way |

The marks of COWD and SESparse are from memory only. No image that VMware itself wrote was looked at.

## Samples
`fixtures/disks/tiny.vmdk` (packed, with its tables at the end), and `split.vmdk` with `split-s001.vmdk` and `split-s002.vmdk`, made by `fixtures/generators/vmdk.py` out of `fat12.img`. All other images are made by `qemu-img` in the tests.

## Identification
`KDMV` at 0 with a version from 1 to 3 and a header that makes sense, or a text that begins with `# Disk DescriptorFile`. `STRUCTURE`. In a hunt, only the first is looked for. The end is that of the last grain, if there are at most 48 tables (1.5 GiB of disk with the usual sizes), else it is asked from the parser, which reads up to 1,024 tables.
A packed image with its tables at the end is found by its second header, too, and that gives the exact start and end.

## Structures
All numbers are little endian, and places are counted in sectors of 512 bytes.

**The descriptor** is a text of lines, in a file of its own or in the first sectors of an image:

```
CID=0123abcd
parentCID=ffffffff
createType="twoGbMaxExtentSparse"
RW 16 SPARSE "split-s001.vmdk"
RW 79 SPARSE "split-s002.vmdk"
```

An extent is: access, sectors, type, file, and for `FLAT` and `VMFS` the first sector in it. `ZERO` has no file. `parentFileNameHint` is the name of the image under this one, and `parentCID` the CID that it had. It is `ffffffff` if there is none.

**A sparse extent** has a header:

| Offset | Bytes | What |
| --- | --- | --- |
| 0 | 4, 4 | `KDMV`, version |
| 8 | 4 | flags: 1 the line ends are there, 2 there is a copy of the tables, 4 grains can be marked as zeros, 10000h packed, 20000h packed grains have a mark |
| 12 | 8, 8 | sectors of the disk, sectors of a grain (128) |
| 28 | 8, 8 | where the descriptor is, and its length; 0 in one part of several |
| 44 | 4 | entries of a table (512) |
| 48 | 8, 8 | the copy of the first table, and the first table; all ones: at the end of the file |
| 64 | 8 | where the grains begin |
| 72 | 1, 4 | it wasn't closed; `0a 20 0d 0a` |
| 77 | 2 | 1 for deflate |

The first table has the places of the others, and those have the places of the grains, 4 bytes for each. 0: it isn't there. 1, with flag 4: zeros.

**A packed grain** begins with its first sector on the disk (8 bytes) and its length (4), and then has a zlib stream. It is filled up to a sector.

**With the tables at the end**, every table has a sector in front of it: length in sectors (8), 0 (4), and 1 for a table, 2 for the first table, 3 for the second header. That header is the same as the first one but has the place of the first table. A sector of zeros is the end.

## What the parser says
See spec/disks.md.

- **No other file is opened because of its name.** They are given as `volumes`: first the files of the extents, in the order of the descriptor and each one once, then the image under it, with its own files behind it. An empty file stands for one that isn't there. A sparse extent of another size than what the descriptor says is an error and isn't used;
  that two of the same size were exchanged can't be seen.
- Bytes in a file that isn't here are `missing`, and never zeros. An `entry` says how many, and which files.
- An image under another whose CID isn't the expected one is an error, and is used all the same.
- A part alone has `part: true`, and its bytes can be read as a disk.
- If a place in the first table is damaged, the copy is used.

## Not done
COWD (`vmfsSparse`) and SESparse, the formats of snapshots on ESXi, are recognized and `unsupported`. Extents that are a device of the computer (`VMFSRDM`) have no bytes.
