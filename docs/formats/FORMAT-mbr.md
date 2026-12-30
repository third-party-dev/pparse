# FORMAT: MBR partition table

Status: complete   Updated: 2026-12-29
(complete = primary and logical partitions are listed, and compared with `sfdisk --json`)
Blocked: none
Producer(s): fdisk, sfdisk, parted, installers of Windows and Linux, imagers of SD cards        Extensions: none of its own (`.img`, `.raw`, `.dd`)        Issue: yannt-lfp3.5

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| UEFI Specification 2.10, 5.2 | official | the table, the protective MBR | facts only |
| Linux, how partitions are numbered | behavior | logical partitions from 5, the third and fourth row of a table in the chain | facts only, no code |
| Output of sfdisk 2.41 | seen | tables with chains, types and gaps | `python/tests/test_disks.py` |

## Samples
`fixtures/disks/mbr.img`, made by `fixtures/generators/mbr.py`. The tests make others with `sfdisk` where it is installed.

## Identification
`55 aa` at 510, `STRUCTURE`. That mark alone proves little: boot sectors of FAT, exFAT and NTFS and a Linux kernel (`HdrS` at 514) have it, too, and are refused. Each of the four rows begins with 00 or 80, at least one has a size,
those with a size have a type and don't begin at sector 0, and they don't overlap.
In a hunt, an extended partition has to begin with a table as well. A table with a row of type `ee` is left to GPT there, whose header says more. The disk ends where its last partition does. If that is behind the end of what is there, at least one partition has to begin before it, and each type needs a name here: 512 bytes of a program can look like a table by chance (seen once in 1 GB of ordinary files), and all behind them would be its disk.

## Structures
| At | Size | What |
| ---: | ---: | --- |
| 0 | 440 | boot code |
| 440 | 4 | disk signature, little-endian; Windows and `blkid` know the disk by it |
| 446 | 4 x 16 | rows: status (80 is active), first place as cylinder, head and sector (3 bytes), type, last place (3 bytes), first sector (4), number of sectors (4) |
| 510 | 2 | `55 aa` |

- **Extended partition** (types 05, 0f, 85): its first sector is a table again. Its first row is a logical partition, counted from this table; the second one leads to the next table, counted from the beginning of the extended partition.
- **Sector size** isn't stored. 512 is taken. It is 4096 if all partitions fit then, and there is nothing where the first one would begin with 512, but something where it begins with 4096.

## What the parser says
Root: `{variant, signature, sector_size, parts}`; `variant` is `protective` or `hybrid` if there is a row of type `ee`. Child number N is partition N. The other nodes are in spec/disks.md.
The chain ends after 256 tables, at a table that it had before, or where there is none. That is an error on the extended partition, and what comes before it is listed.

## Not done
The places as cylinder, head and sector are not read: they are wrong on any disk above 8 GB. Types stand for several systems each, so `type_name` is the usual one.
Tables inside of a partition of BSD, Minix or Solaris (disklabels) are not read.
