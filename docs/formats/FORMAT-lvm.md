# FORMAT: physical volumes of LVM 2

Status: linear, striped, mirror, RAID, thin and snapshot volumes complete; caches show what is behind them   Updated: 2026-12-29
(complete = the logical volumes have the same bytes as the devices that LVM 2.03.31 and Linux 6.18 and 7.0 make of them, on one disk and on up to six)
Blocked: none
Producer(s): LVM 2, installers of Linux distributions        Extensions: none, it is a disk or a partition        Issue: yannt-lfp3.17, yannt-lfp3.19

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| Disks that LVM 2.03.31 made and read in a virtual machine (QEMU, Linux 6.18.5), 2026-12-29 | program | label, header, ring, text, linear and striped segments | compared with, byte for byte |
| The same with Linux 7.0.0, 2026-12-29: every type in "Segments of other types" below, and a RAID 1, 5 and 10 that were written to while one disk was away | program | layouts of RAID, its superblocks, thin pools, old snapshots, caches | 38 volumes have the same SHA-256 as the device of the kernel. The disks aren't kept |
| The layout of the label and of the headers | from memory | names and offsets of the fields, the start of the checksum | confirmed by the disks above. No source code was read |

The bit that marks metadata as ignored, and the header of LVM 1, are from memory only.

## Samples
`fixtures/disks/lvm-a.img` and `lvm-b.img`, made by `fixtures/generators/lvm.py`. LVM itself reads them: `pvs`, `lvs --segments` and `vgcfgbackup` say what the script wrote, and `vgchange -ay` makes three devices with the right SHA-256. (LVM skips devices under 2 MiB, so zeros were added behind them for that.)

## Identification
`LABELONE` in one of the first four sectors, almost always the second, with its own number at +8 and `LVM2 001` at +24. `STRUCTURE`. In a hunt, the checksum of the label has to be right. The header has the length of the volume.

## Structures
All numbers are little endian. A sector has 512 bytes.

**The label** (one sector): `LABELONE`, its sector (8 bytes), a checksum of all from +20 on (4), where the header is (4, always 32), `LVM2 001`. The header is the UUID (32 letters and digits without hyphens), the length of the volume (8), and two lists of (offset, length) that end with zeros: where the data is, and where the metadata is.

**The metadata** begins with one sector: a checksum of the rest (4), ` LVM2 x[5A%r0N*>`, version (4), its own offset (8) and length (8), and then rows of (offset, length, checksum, flags) with 8, 8, 4 and 4 bytes. The first row is the text that counts. Behind the sector is a ring: each change writes a whole new text behind the last one,
beginning with a sector, and goes on at the start of the ring when it is full. So older texts are still there.

The checksum is a CRC-32 (polynomial `edb88320`, from the lowest bit on) that begins with `f597a6cf` and isn't turned over at the end.

**The text** has `name = value` and `name { ... }`. A value is a number, a text in quotes, or a list. `#` begins a comment. The first block is the group. It has all physical volumes (`pe_start` in sectors, `pe_count`) and all logical ones, whose segments say where their extents are:

```
segment1 {
start_extent = 0
extent_count = 4
type = "striped"
stripe_count = 2
stripe_size = 2
stripes = [
"pv0", 18,
"pv1", 10
]
}
```

A linear segment is one with a single stripe. Every physical volume has the same text.

## Segments of other types
A segment names other logical volumes, whose names end in what they are for (`_rimage_0`, `_tdata`). They aren't `VISIBLE`.

**RAID** has `raids`, a list of (superblock, data) for each disk, `device_count` and `stripe_size`. (`raid0` has `raid0_lvs`, without superblocks, and `stripe_count`. `mirror` has `mirrors` with offsets.) The types are the layouts of md:

| Type | Parity of stripe `r` with `n` disks | The data |
| --- | --- | --- |
| `raid4` | disk 0 | the others in order |
| `raid5_n` | the last disk | in order |
| `raid5_ls`, which is also `raid5` | `n-1 - r%n` | begins behind the parity, and goes around |
| `raid5_la` | `n-1 - r%n` | in order, without the parity |
| `raid5_rs`, `raid5_ra` | `r%n` | as `ls` and `la` |
| `raid6_zr`, which is also `raid6` | `r%n` and the next one | in order, without the two |
| `raid6_nr` | `n-1 - (r+1)%n` and the next one | in order, without the two |
| `raid6_nc` | `n-1 - r%n` and the next one | begins behind the two, and goes around |
| `raid6_ls_6` and others with `_6` | as RAID 5 with one disk less | the last disk has the second parity |
| `raid10`, `data_copies` | none | copy `j` of chunk `c` is on disk `(c*copies + j) % n` |

**The superblock** of a disk (`_rmeta_`): `DmRd`, features (4), number of disks (4), its own number (4), events (8), a bit for each disk that failed (8), and up to which sector it is filled (8, all ones when it is whole). A disk with fewer events than the others is out of date. `raid1` with integrity has the bytes in the volume `origin` of the segment `integrity`.

**A thin pool** has the volumes `metadata` and `pool`, and a chunk size. The metadata is in blocks of 4 KiB with a CRC-32C (not turned over at the end) mixed with a number for each kind of block: 160774 for the first one, 121107 for the nodes of trees. The first one has the number 27022010 at +32, the root of the tree of volumes at +320, and the sectors of a chunk at +336.
A node has flags (1 has others below it, 2 is a leaf), its own number, how many entries it has and how many fit, and the size of a value; then all keys, and then all values. The key of the first tree is `device_id`, and its value the root of the volume's own tree. There, the key is the chunk of the volume, and the value the chunk of the pool, 24 bits to the left.
A chunk without an entry was never written: it is in `external_origin`, or zero.

**A snapshot of the old kind** is three volumes: the origin, the store (`cow_store`, which has the name of the snapshot), and `snapshot0` or so, whose segment ties them together. The store begins with a chunk: `SnAp`, valid (4), version 1 (4), sectors of a chunk (4). Then comes a list in one chunk of (chunk, place in the store), 16 bytes for each, then the chunks that it names, the next list, and so on up to an entry with the place 0. What isn't in a list is as it is in the origin.

**Caches** (`cache`, `writecache`) name the slow volume `origin`.

## What the parser says
See spec/disks.md.

- **The newest text counts,** of all metadata of all volumes that are given. A volume whose text is older is used, with an error.
- Bytes on a volume that isn't here are `missing`, with its UUID. They are never zeros.
- The text comes from the disk: at most 16 MiB, 32 levels, 4,096 logical volumes and 65,536 segments. Pieces past the end of a volume or over one another, and volumes made of themselves, are errors of their entry.
- **Several volumes** belong together by `group_uuid`: `--volumes` gives them, and a hunt groups them by the claim `by-id` (spec/hunting.md, "Relating findings").
- `history` has the older texts of the first ring that can still be read whole. What they say of the volumes isn't shown.

- **RAID** reads a copy that is here and up to date. Data on a disk of RAID 4, 5 or 6 that isn't is an error: nothing is worked out from the parity.
- **A cache isn't read.** The volume has the bytes behind it, and `stale: true` if newer ones can be in the cache.
- A snapshot whose lists take more than 960 KiB is an error (`limit`).
- A snapshot that ran full, and pools whose tables have a wrong checksum, are errors.

## Not done
Working out missing data from parity; what is in a cache; a RAID that is being reshaped, a snapshot that is being merged, VDO: these are entries with the error `unsupported`. LVM 1 is only recognized.
