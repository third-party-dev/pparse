# FORMAT: QCOW2 and QCOW, disks of QEMU

Status: complete   Updated: 2026-12-29
(complete = the disk is the same as what `qemu-img convert -O raw` makes, for versions 1, 2 and 3, each kind of cluster, both compressions, snapshots and chains of images)
Blocked: none
Producer(s): QEMU, libvirt, cloud images        Extensions: `.qcow2`, `.qcow`, often `.img`        Issue: yannt-lfp3.14

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| [qcow2](https://www.qemu.org/docs/master/interop/qcow2.html) in QEMU's manual, for 11.2.50, read 2026-12-29 | official (GPL-2) | features, extensions, packed clusters, entries with subclusters, snapshots, clusters in another file | facts only, read in extracts |
| `qemu-img` 10.2.1 | program | all of the above and version 1 | compared with, byte for byte |

The header of version 1 is from memory, and confirmed by `qemu-img`: it writes images that this parser reads, and reads those of `fixtures/generators/qcow2.py`. It can't write packed clusters for version 1 any more, so only the generator makes those.

## Samples
`fixtures/disks/tiny.qcow2`, made by `fixtures/generators/qcow2.py` out of `fat12.img`. All other images are made by `qemu-img` in the tests.

## Identification
`QFI fb` at 0 and a version from 1 to 3, `STRUCTURE`. In a hunt, the first table has to be where one can be, with entries that are multiples of a cluster. The end is that of the last cluster with a count of references. An image in which free clusters are at the end is longer than that. Version 1 has no counts, and its end is open.

## Structures
All numbers are big endian. A cluster has 512 bytes to 2 MiB.

| Offset | Bytes | Versions 2 and 3 | Version 1 |
| --- | --- | --- | --- |
| 0 | 4, 4 | `QFI fb`, version | the same |
| 8 | 8, 4 | where the name of the image under it is, and its length | the same |
| 20 | 4 | bits of a cluster | time |
| 24 | 8 | bytes of the disk | the same |
| 32 | 4 | encryption: 0, 1 AES, 2 LUKS | bits of a cluster (1 byte), bits of a second table (1) |
| 36 | 4 | entries of the first table | encryption |
| 40 | 8 | the first table | the same |
| 48 | 8, 4 | table of the counts, in clusters | |
| 60 | 4, 8 | snapshots, and their list | |
| 72 | 8, 8, 8 | version 3: features that a reader must know, may ignore, and that a writer has to clear | |
| 96 | 4, 4, 1 | version 3: bits of a count as a power of two, length of the header, compression (1 is zstd) | |

Behind the header are extensions: a type, a length, and data up to a multiple of 8. `e2792aca` is the format of the image under it, `44415441` the name of the file with the clusters.

A place on the disk is found through two tables. An entry of the first has the offset of a second one, and an entry of that one is

- **0:** never written. The bytes are those of the image under this one, or zeros if there is none or it is shorter.
- **an offset**, with bit 63 if nobody else uses the cluster. Bit 0 says that it is all zeros (version 3).
- **bit 62: packed.** With x = 62 - (bits of a cluster - 8), the lower x bits are the offset, and those above are how many more sectors of 512 bytes it touches. The last sector can hold other data. The codec is deflate without a header, or zstd. In version 1 this is bit 63, and the length is in bytes.
- **with subclusters** (feature 16): 16 bytes. The second half has 32 bits for "is zeros" and 32 for "is here", one for each part of the cluster.

A snapshot is a first table of its own, with a name. It shares the clusters that are the same.

## What the parser says
See spec/disks.md. The tables are read when somebody reads the disk, so an image of any size opens at once.

- **What is under an image is never opened by itself.** The name can be any file of the computer, which is a known way to make a program read what it shouldn't. It is said in `backing_file`, and the bytes that aren't here have the error `truncated` and the name. The caller gives the files as `volumes`: first the file with the clusters if there is one, then the images from the top down. At most 16 are read.
- `state` is `dirty` if the bit for that is set, or the one for "corrupt". The latter is an error as well.
- An image that ends too early opens, and says so.
- The counts of references are only used for the end in a hunt and for that error. They aren't compared with the tables: `qemu-img check` does that.

## Not done
Encrypted disks. Bitmaps are only named in `features`. The state of a machine in a snapshot is only counted (`state_size`).
