# FORMAT: physical volumes of LVM 2

Status: linear and striped volumes complete, others named   Updated: 2026-12-29
(complete = the logical volumes have the same bytes as the devices that LVM 2.03.31 and Linux 6.18 make of them, on one disk and on two)
Blocked: none
Producer(s): LVM 2, installers of Linux distributions        Extensions: none, it is a disk or a partition        Issue: yannt-lfp3.17

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| Disks that LVM 2.03.31 made and read in a virtual machine (QEMU, Linux 6.18.5), 2026-12-29 | program | label, header, ring, text, linear and striped segments | compared with, byte for byte |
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

## What the parser says
See spec/disks.md.

- **The newest text counts,** of all metadata of all volumes that are given. A volume whose text is older is used, with an error.
- Bytes on a volume that isn't here are `missing`, with its UUID. They are never zeros.
- The text comes from the disk: at most 16 MiB, 32 levels, 4,096 logical volumes and 65,536 segments. Pieces past the end of a volume or over one another, and volumes made of themselves, are errors of their entry.
- **Several volumes** belong together by `group_uuid`: `--volumes` gives them, and a hunt groups them by the claim `by-id` (spec/hunting.md, "Relating findings").
- `history` has the older texts of the first ring that can still be read whole. What they say of the volumes isn't shown.

## Not done
Segments of other types (mirrors, RAID, thin pools, snapshots, caches) are entries with the error `unsupported`. LVM 1 is only recognized.
