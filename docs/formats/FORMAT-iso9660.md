# FORMAT: ISO 9660

Status: complete   Updated: 2026-12-29
(complete = names, links and bytes are the same as those of xorriso, for discs of xorriso and genisoimage with each kind of name, two sessions, a file of 4.3 GB in two extents, and a disc that is a partitioned disk as well)
Blocked: none
Producer(s): xorriso, genisoimage, mkisofs, every program that writes CDs        Extensions: `.iso`        Issue: yannt-lfp3.11

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| ECMA-119, 4th edition (the same text as ISO 9660) | official | descriptors, directories, dates | facts only |
| IEEE P1281 (SUSP) and P1282 (RRIP), drafts 1.12 | draft | Rock Ridge | the same |
| "El Torito" Bootable CD-ROM Format Specification 1.0 | official | the boot catalog | the same |
| xorriso 1.5.6, genisoimage 1.1.11, `isoinfo` | seen | names, targets, sessions, zisofs, sizes of blocks | `python/tests/test_iso9660.py` |

## Samples
`fixtures/disks/tiny.iso`, made by `fixtures/generators/iso9660.py`. The tests make others with xorriso and genisoimage where they are installed.

## Identification
`CD001` at 32,769, `STRUCTURE`, and a type of descriptor before it. It supersedes `mbr` and `gpt`. In a hunt, the root directory has to begin with a record of itself, which later sessions of a disc don't have where the start of their session would put it.

## Structures
Sectors of 2,048 bytes; blocks of 512, 1,024 or 2,048. Most numbers are there twice, little-endian and then big-endian. The first 16 sectors belong to nobody.

- **Descriptors** from sector 16 on: 0 for starting (El Torito), 1 the primary one, 2 another view (`%/@`, `%/C` or `%/E` at 88 is Joliet; version 2 is ISO 9660:1999), 255 the end. The size in blocks is at 80, the size of a block at 128, the root's record at 156.
- **Record of a file:** length, blocks of old attributes in front of the bytes, first block (2), bytes (10), date (18: years since 1900, zone in quarters of an hour), flags (25: 1 hidden, 2 directory, 4 associated, 128 goes on in the next record), name (33). No record crosses the end of a sector.
- **Rock Ridge** is behind the name: `PX` rights and owner, `NM` name, `SL` target in parts, `TF` times, `PN` device, `CE` "goes on there". A directory deeper than eight levels is stored elsewhere (`RE`), and a file in its place says where (`CL`).
- **El Torito:** a catalog of entries with 32 bytes. Each says where an image begins and how many sectors of 512 bytes are loaded, but not how long it is.
- **zisofs:** `ZF` behind the name; then the bytes are a head, a table of places, and blocks of 32 to 128 KiB, each packed with zlib. A block without bytes is full of zeros.
- **Sessions:** each has descriptors of its own 16 sectors behind its start, and its directories name old files, too. xorriso writes a copy of the newest descriptors to sector 16 of an image, and begins the first session at sector 32. Otherwise the next session begins behind the last one, on a CD 6,900 or 11,400 sectors later.

## What the parser says
Root: `{variant, views, label, system, volume_set, publisher, preparer, application, crtime, mtime, block_size, blocks, size, sessions, hybrid, free_areas, free}`. The rest is in spec/disks.md.

- `;1` is left out of a name, and a dot that nothing follows. `short_name` is the plain name if it differs by more than capital letters.
- Two names with the same first block and length are a `hardlink`, for up to 131,072 files. Some programs store equal files once, and nobody can tell that from a link.
- Rock Ridge alone knows of zisofs. By another view, such a file has its packed bytes, as on Windows.
- The length of a boot image is that of its floppy disk, of the partitions or the FAT in it, or what is loaded.
- `free` is what no view and no session uses.

## Not done
Attributes and access lists that xorriso stores (AAIP), High Sierra (`CDROM` at 32,777, before 1988), files of a set of several discs, zisofs version 2, Apple's HFS on the same disc. A hunt takes only the first session of a disc whose sessions were appended.
