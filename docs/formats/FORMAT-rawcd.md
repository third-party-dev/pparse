# FORMAT: raw images of CDs, and cue sheets

Status: complete   Updated: 2026-12-29
(complete = the tree and the bytes of a disc are the same as those of its plain image, for sectors of 2,352, 2,336 and 2,448 bytes in mode 1 and in mode 2)
Blocked: none
Producer(s): cdrdao, programs that copy CDs and games        Extensions: `.bin`, `.img`, `.cue`        Issue: yannt-lfp3.13

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| ECMA-130, 2nd edition (ecma-international.org), 14.3, as cdrdao's `trackdb/lec.cc` and the CRC catalogue (reveng) quote it | official, second hand | the polynomial of EDC, the bytes it covers, their order | facts only. The text itself was not read |
| `linux/cdrom.h` | header | sizes of sectors, subheaders, EDC and ECC | facts only |
| Specification of CueSharp 0.5 (wyday.com), manuals of cue2toc and GNU ccd2cue | documentation, in extracts | commands, types of files and tracks | facts only |

No other program was compared with: none that reads these images is installed here. The tests compare with the plain image instead.

## Samples
`fixtures/disks/cd.bin` and `cd.cue`, made by `fixtures/generators/rawcd.py` out of the disc of `iso9660.py`.

## Identification
`00 ff*10 00` at 0, `STRUCTURE`, and an address behind it that is one. Sectors without heads are found by `CD001` at 37,385. A cue sheet is found by its commands: `FILE` and then `TRACK`, with nothing else before them than what can be there.
In a hunt, a track counts if the sector behind the first one has the next address. The last sector with the address that it should have is its end.

## Structures
A sector has 2,352 bytes: the mark (12), its address as minutes, seconds and sectors in decimal digits (3), the mode (1), and then

- **mode 1:** 2,048 bytes of data, a checksum (EDC) of all before it, 8 zeros, and 276 bytes that repair errors (ECC).
- **mode 2 with subheaders (XA):** 4 bytes twice, and then 2,048 bytes, EDC and ECC, or if bit 5 of the third byte is set, 2,324 bytes and an EDC that can be 0.
- **music:** nothing but sound, 588 times left and right with 16 bits each.

EDC is a CRC-32 with the polynomial `8001801b`, from the lowest bit on, that begins with 0. The addresses begin at 00:02:00. Some images have 96 bytes of subchannels behind each sector, and some leave out the first 16 bytes.

A cue sheet has one command in each line. Times are `minutes:seconds:sectors` from the beginning of the file, and `INDEX 01` is where a track begins.

## What the parser says
rawcd: `{sector_size, sectors, first, tracks}`, and with the profile `rawcd-checked` also `damaged` and `damaged_sectors` (the first 256). cue: `{title, performer, songwriter, catalog, tracks, files}`. The entries are in spec/disks.md.

- **Tracks are found by looking at one sector in each second,** and between two that differ, by halves. A track has at least four seconds on a real disc. Two tracks of the same kind next to each other look like one: only a cue sheet tells them apart.
- One damaged sector doesn't end a track.
- The image ends where the file ends. Nothing says how long it should be, so one that is cut has fewer sectors, and the file system in it says that something is missing.

## Not done
ECC isn't used to repair a sector. The bytes 2,048 to 2,324 of the second form of mode 2, which films have, are only in the raw image. A disc whose first track is music has a file system that counts from the start of the disc, and it isn't found yet. NRG, MDF, CHD and CCD.
