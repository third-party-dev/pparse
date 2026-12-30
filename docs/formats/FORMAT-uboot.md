# FORMAT: U-Boot's legacy images, its environment, and the partitions of flash chips

Status: complete, but for the headers that chip makers put before U-Boot itself   Updated: 2026-12-29
(complete = images are the same as those of `mkimage` and `dumpimage`, environments the same as those of `mkenvimage` and `fw_printenv`)
Blocked: none
Producer(s): U-Boot, and nearly every router with Linux        Extensions: `.uimage`; the others have none        Issue: yannt-lfp3.21, yannt-lfp3.31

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
- **A file is an environment** only if nothing else is behind it than `ff` or 0. The dump of a chip can begin with one, too: `mtd` finds how that is divided. 72 bytes are looked at every 4 KiB of the first 64 KiB behind it, and at the next 128, 256 and 512 KiB and 1 MiB.
- If there are older texts behind the end, up to 96 KiB are compared, and the copies are two findings.

## Partitions (`mtd`)
Some makers put a table on the chip. It is taken first:

| `source` | Where | Mark | Contents |
| --- | --- | --- | --- |
| `esp32` | 8000h, or another multiple of 1000h up to 20000h | `aa 50` in each row | rows of 32 bytes, little endian: type, subtype (1 each), offset, size (4 each), name (16), flags (4; 1 encrypted, 2 read-only), then `eb eb`, 14 bytes `ff` and the MD5 of the rows |
| `qualcomm` | the second page of the part `0:MIBIB` | `aa 73 ee 55 db bd 5e e3` | version (3 or 4), number of rows, and rows of 28 bytes, little endian: name (16), first erase block, number of blocks (`ffffffff`: the rest), attributes |
| `redboot` | an erase block, often the last | the name `FIS directory` | rows of 256 bytes in the byte order of the processor: name (16), address, address in memory, size, entry, length of the data. `ff` at the start is a deleted row, `ff ff` the end |

- **ESP32:** the first nibble of byte 3 of the boot loader (`e9` at 0, 1000h or 2000h) is the size of the chip, 1 MiB shifted by it.
- **Qualcomm** doesn't say how large an erase block is. 64, 128, 256, 512 and 4 KiB are tried: the table has to be in the part `0:MIBIB`, and the size in which most parts begin with something known is taken.
- **RedBoot** has addresses of the processor. The row that the directory has for itself says which one its place on the chip has.
- In a hunt, where the chip begins follows from the table: for the ESP32 with the boot loader or a program in its place, for Qualcomm with the page `ac 9f 56 fe 7a 12 7f cd` before the table, for RedBoot with the lowest address.

Evidence: `gen_esp32part.py` of ESP-IDF 5.3 reads our table (yes, up to its rule that programs begin at multiples of 64 KiB). The other two are as Linux 6.1 and 6.12 read them (`qcomsmempart.c`, `redboot.c`). The page before Qualcomm's table is from a description on the web.

On other chips there is no table. Two texts describe them, which are often on them:

- `mtdparts=DEVICE:PARTS;DEVICE:PARTS`, in the environment or in the arguments of the kernel. `PARTS` is `SIZE@OFFSET(NAME)ro` with commas. A size has the unit `k`, `m` or `g`, or is `-` for all that is left. Without an offset, a part begins where the last one ended.
  Rockchip's device `rk29xxnand` counts in sectors of 512 bytes, in a text with `PARM` in front of it.
- a node with `compatible = "fixed-partitions"` in a device tree. The nodes in it have `reg` and `label`.

No table is at a place where nothing else could be, so no file is identified as `mtd`: a hunt finds one, and `--parser mtd` reads one. **A description fits** if all parts begin at multiples of 4 KiB and end inside the chip, whose length is a multiple of 4 KiB as well. Of several, one that ends exactly at the end is taken first, then one whose last part has the rest, then any other.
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
