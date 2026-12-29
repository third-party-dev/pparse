# FORMAT: U-Boot's legacy images, its environment, and the partitions of flash chips

Status: complete, but for the headers that chip makers put before U-Boot itself   Updated: 2026-12-29
(complete = images are the same as those of `mkimage` and `dumpimage`, environments the same as those of `mkenvimage` and `fw_printenv`)
Blocked: none
Producer(s): U-Boot, and nearly every router with Linux        Extensions: `.uimage`; the others have none        Issue: yannt-lfp3.21

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| `mkimage`, `dumpimage`, `mkenvimage` 2025.10 | programs | images of one and several parts, all names of types, systems, processors and compressions, environments of 1 to 256 KiB | compared with |
| `fw_printenv` (libubootenv) | program | which of two copies is taken | compared with |
| U-Boot's `include/image.h`, `env/common.c`; Linux' `drivers/mtd/parsers/cmdlinepart.c`, `fixed-partitions.yaml` | from memory | layouts | the first two are confirmed by the programs, the last two only by our own tests |

## Samples
`fixtures/flash/multi.uimage`, `env.bin` and `nor.bin`, made by `fixtures/generators/uboot.py`. No dump of a real device was looked at.

## Legacy images (`uimage`)
A header of 64 bytes, big endian:

| Offset | Bytes | What |
| --- | --- | --- |
| 0 | 4 | `27 05 19 56` |
| 4 | 4 | CRC-32 of the header, with zeros here |
| 8, 12 | 4, 4 | time, and length of the data |
| 16, 20 | 4, 4 | load address, and where to start |
| 24 | 4 | CRC-32 of the data |
| 28, 29, 30, 31 | 1 each | system, processor, type, compression |
| 32 | 32 | name |

The types 4 (`multi`) and 6 (`script`) have a list of lengths in front of the data, with a 0 at the end. Each part is filled up to a multiple of 4. FIT images are in [FORMAT-fdt.md](FORMAT-fdt.md).

## The environment (`uboot_env`)
CRC-32 of all that follows (4 bytes, in the byte order of the processor), with two copies a flag (1 byte), then texts `NAME=VALUE`, each with a zero behind it, and one zero more. The rest is filled with one value, mostly 0, or has pieces of older texts.

- **There is no mark and no length.** So a hunt looks for `bootcmd=`, `bootdelay=` and `baudrate=`, goes back to where the texts begin, and compares the checksum for each multiple of 256 bytes up to 256 KiB. Only a right checksum is an answer. The environment that is built into U-Boot has none, and isn't found.
- A file is tried if a usual name is at 4 or 5. The whole length of the file is one of the sizes.
- **Of two copies**, the one with the higher flag counts, and 0 is higher than 255. The second one is looked for behind the first, at the next multiple of the size of a block (4, 8, 64, 128 or 256 KiB), if there are only `ff` or 0 between them.
- If there are older texts behind the end, up to 96 KiB are compared, and the copies are two findings.

## Partitions (`mtd`)
A flash chip has no table. Two texts describe it, which are often on it:

- `mtdparts=DEVICE:PARTS;DEVICE:PARTS`, in the environment or in the arguments of the kernel. `PARTS` is `SIZE@OFFSET(NAME)ro` with commas. A size has the unit `k`, `m` or `g`, or is `-` for all that is left. Without an offset, a part begins where the last one ended.
- a node with `compatible = "fixed-partitions"` in a device tree. The nodes in it have `reg` and `label`.

They are evidence and no table at a known place, so no file is identified as `mtd`. **A description fits** if all parts begin at multiples of 4 KiB and end inside the chip, whose length is a multiple of 4 KiB as well. Of several, one that ends exactly at the end is taken first, then one whose last part has the rest, then any other.
A hunt also asks for more, unless the length is exactly right: something known begins in one of the parts, or the text is in a part called `env`, `dtb`, `fdt`, `kernel` or `conf`. The dump has to begin where the chip does, and has to be without the spare bytes of NAND.

If the text is in an image that was found before it, such as a packed kernel, a hunt doesn't see it, except for the first 96 KiB of a device tree.

## U-Boot itself
It has no mark. Its version, `U-Boot 2024.01 (May 01 2024 - 12:50:30 +0000)`, is in the catalog as `u-boot`, and in `loaders` of `mtd`.

## What the parsers say
See spec/disks.md.

## Open
- The first stage (SPL) has a header of the chip's maker, and those aren't read.
- Environments with a checksum of another kind or that are encrypted, and those in a file on FAT or ext4 with an odd size are read only if the file is the whole environment.
- U-Boot looks for the partitions of `mtdparts` in the variable of that name; here all texts count, in the order of their places.
