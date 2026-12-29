# FORMAT: GPT partition table

Status: complete   Updated: 2026-12-29
(complete = both tables are read and compared; partitions are the same as those of `sfdisk --json`)
Blocked: none
Producer(s): fdisk, sfdisk, sgdisk, parted, installers of all systems since about 2010        Extensions: none of its own (`.img`, `.raw`, `.dd`)        Issue: yannt-lfp3.6

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| UEFI Specification 2.10, 5.3 | official | header, rows, checksums, the copy, attributes | facts only |
| Output of sfdisk 2.41 | seen | tables with gaps between the numbers, types of partitions (`sfdisk -T -X gpt`) | `python/tests/test_disks.py` |

## Samples
`fixtures/disks/gpt.img`, made by `fixtures/generators/gpt.py`, which can also make sectors of 4096 bytes. The tests make others with `sfdisk` where it is installed.

## Identification
`EFI PART` in sector 1, at 512 or 4096, `STRUCTURE`. It takes the place of `mbr`, which every such disk has in sector 0. If the first header is gone, a row of type `ee` in the MBR makes the probe look at the last sector.
In a hunt, each of the two headers says where it is and where the other one is, so both say where the disk begins and ends. The size of a sector is the one for which the checksum of the rows is right. A disk whose beginning is missing isn't found by its end: a finding has to begin inside of what is searched.

## Structures
Header, little-endian, in sector 1 and in the last sector:

| At | Size | What |
| ---: | ---: | --- |
| 0 | 8 | `EFI PART` |
| 8 | 4 | revision, `00 00 01 00` |
| 12 | 4 | size of the header, 92 |
| 16 | 4 | CRC-32 of the header, with zeros here |
| 24, 32 | 8, 8 | sector of this header, and of the other one |
| 40, 48 | 8, 8 | first and last sector for partitions |
| 56 | 16 | GUID of the disk |
| 72 | 8 | sector where the rows begin |
| 80, 84 | 4, 4 | number of rows (128), size of a row (128) |
| 88 | 4 | CRC-32 of all rows |

A row: type (16), GUID (16), first and last sector (8, 8), attributes (8), name in UTF-16 (72). A type of zeros is an unused row. The first three fields of a GUID are little-endian.

## What the parser says
Root: `{guid, sector_size, parts, first, second}`. The first table is taken if it is right, then the second one, then what can be read of the first. Anything wrong with either is an error of the root. Child number N is partition N. The other nodes are in spec/disks.md.
Rows of more than 1 MiB in all are not read (`limit`). A partition outside of the place for partitions, or one that overlaps another, has an error and is listed.

## Not done
What the bits of `attributes` mean beyond the first three differs from type to type, so the number is given as it is.
