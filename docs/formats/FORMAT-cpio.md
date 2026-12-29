# FORMAT: cpio (container)

Status: complete   Updated: 2026-12-29
(complete = the five variants are parsed, and compared with GNU cpio 2.15 for the four that it writes)
Blocked: none
Producer(s): GNU cpio, bsdcpio, the Linux kernel's `gen_init_cpio`, dracut, mkinitcpio, RPM (as payload)        Extensions: `.cpio`, `.img` (initramfs)        Issue: yannt-lfp3.4

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| Linux, `Documentation/driver-api/early-userspace/buffer-format.rst` | official | `newc`, `crc`, several archives in one initramfs, compressed ones behind them | facts only |
| FreeBSD, `cpio(5)` | manual page | all variants, sizes of fields, padding | facts only |
| Output of GNU cpio | seen | that `crc` has 0 for all but regular files; where the data of hard links is | `python/tests/test_cpio.py` |

## Samples
`fixtures/cpio`, made by `fixtures/generators/cpio.py`. The tests make others with the program `cpio` where it is installed.

## Identification
At 0: `070701` (newc), `070702` (crc), `070707` (odc), and the 16-bit number 070707 in the byte order of the writer: `c7 71` (old-little) or `71 c7` (old-big).
`STRUCTURE`: every field of the first header is a number, the name has a possible length, and the mode a known kind of file.
In a hunt, the name has to end where the header says. The mark of the oldest variant has only two bytes, so there the next header has to be right, too.

## Structures
A member is header, name with a zero, padding, data, padding. The archive ends with a member called `TRAILER!!!`, and is filled up with zeros to 512 bytes.

| Variant | Header | Numbers | Padding of name and data |
| --- | ---: | --- | ---: |
| newc, crc | 110 | 8 hexadecimal digits | 4 |
| odc | 76 | 6 octal digits; 11 for time and size | none |
| old-little, old-big | 26 | 16 bits; time and size 32 bits, upper half first in both | 2 |

- `newc`: inode, mode, uid, gid, nlink, mtime, size, dev major and minor, rdev major and minor, length of the name, checksum.
- `crc`: as newc, and the checksum is the sum of the bytes of a regular file, modulo 2^32. It is no CRC.
- odc and old: dev, inode, mode, uid, gid, nlink, rdev, mtime, length of the name, size.
- A symbolic link has its target as data, without a zero.
- Hard links are members with the same device and inode. In newc and crc only the last one has the data and the others have size 0; in the others each one has it.

## What the parser says
One `entry` for each member, with the fields that spec/disks.md names. `TRAILER!!!` is none. Several archives with at most 1 MiB of zeros between them are one list, and `archive` is the number from the second on.
What follows and is no cpio is a `trailing` node, opened if one parser fits.

## Not done
Names are not made shorter: `./etc/passwd` stays as it is. A hard link to such a name has no `target`, since a path takes the `./` out; its `linkname` says where the data is.
If the archive is cut before the member with the bytes of a hard link, the names before it are regular files of 0 bytes with `nlink` above 1: what they are isn't known by then.
