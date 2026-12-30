# Firmware

A router, a camera or a phone has no disk that you could take out. What it runs is in **flash memory**, a chip on its board, and what goes into that chip is called **firmware**. Models are there, too, since a camera that knows a face from a dog has to keep that knowledge somewhere. This chapter is about the formats that firmware is made of.

> **The question.** You have a file that somebody calls an update. It has a kernel in it, and more. What tells you where each part is, and whether it's complete?

## A list of the hardware

A PC asks its hardware what is there. Small boards can't do that: nothing on the board answers, so the kernel has to be told that there is a serial port at address `9000000`. It gets a list, the **device tree**, and the file with it is a `.dtb`.

`board.dtb` describes a board that nobody built. It has 636 bytes, and real ones have some 10,000 to 200,000:

```console
$ xxd -l 160 board.dtb
00000000: d00d feed 0000 027c 0000 0048 0000 0204  .......|...H....
00000010: 0000 0028 0000 0011 0000 0010 0000 0000  ...(............
00000020: 0000 0078 0000 01bc 0000 0000 8000 0000  ...x............
00000030: 0000 0000 0000 1000 0000 0000 0000 0000  ................
00000040: 0000 0000 0000 0000 0000 0001 0000 0000  ................
00000050: 0000 0003 0000 001a 0000 0000 4120 626f  ............A bo
00000060: 6172 6420 7468 6174 206e 6f62 6f64 7920  ard that nobody
00000070: 6275 696c 7400 0000 0000 0003 0000 000b  built...........
00000080: 0000 0006 7465 7374 2c62 6f61 7264 0000  ....test,board..
00000090: 0000 0003 0000 0004 0000 0011 0000 0001  ................
```

`d0 0d fe ed` is the mark. The numbers are **big endian**: the most important byte is first, so `0000 027c` is 636, the length. This is the other way round than in nearly all formats in this book.

What follows the header is a row of tokens. `0000 0001` begins a node, and `0000 0003` is a property: its length, where its name is, and the value. At `5c` the first value begins, a text. The names are at the end of the file, each only once, because names like `compatible` are in every node. pparse puts it together:

```console
$ pparse parse board.dtb | cut -c1-110
node @1:0+636 = 40003([["version", 17], ["size", 636], ["boot_cpu", 0], ["reserved", [[2147483648, 4096]]], ["
  property @1:92+26 = 40003([["name", "model"], ["text", "A board that nobody built"]])
  property @1:132+11 = 40003([["name", "compatible"], ["text", "test,board"]])
  property @1:156+4 = 40003([["name", "#address-cells"], ["cells", [1]]])
  property @1:172+4 = 40003([["name", "#size-cells"], ["cells", [1]]])
  property @1:188+6 = 40003([["name", "local-mac-address"], ["bytes", h'020000000001']])
  node = 40003([["name", "chosen"]])
  property @1:220+34 = 40003([["name", "chosen/bootargs"], ["text", "console=ttyS0 root=/dev/mtdblock2"]])
  node = 40003([["name", "memory@80000000"]])
  property @1:292+7 = 40003([["name", "memory@80000000/device_type"], ["text", "memory"]])
  property @1:312+8 = 40003([["name", "memory@80000000/reg"], ["cells", [2147483648, 268435456]]])
  node = 40003([["name", "soc"]])
  property @1:344+4 = 40003([["name", "soc/#address-cells"], ["cells", [1]]])
  property @1:360+4 = 40003([["name", "soc/#size-cells"], ["cells", [1]]])
  property @1:376+0 = 40003([["name", "soc/ranges"]])
  node = 40003([["name", "soc/serial@9000000"]])
  property @1:408+17 = 40003([["name", "soc/serial@9000000/compatible"], ["text", ["ns16550a", "ns16550"]]])
  property @1:440+8 = 40003([["name", "soc/serial@9000000/reg"], ["cells", [150994944, 256]]])
  property @1:460+4 = 40003([["name", "soc/serial@9000000/clock-frequency"], ["cells", [24000000]]])
  property @1:476+5 = 40003([["name", "soc/serial@9000000/status"], ["text", "okay"]])
  property @1:496+4 = 40003([["name", "soc/serial@9000000/id"], ["cells", [7]]])
```

*How does pparse know that one is text and another one isn't?* It doesn't. The format has only bytes, and the driver that reads a property knows what it is. pparse guesses, by the same rule as `dtc`, the program that makes these files. What can be printed and ends with a zero is `text`, a length that can be divided by 4 means numbers (`cells`), and the rest is `bytes`. The guess is
in the value of the node, and the bytes are always there:

```console
$ pparse get 'board.dtb#ns+fdt:/memory@80000000/reg' --bytes | xxd
00000000: 8000 0000 1000 0000                      ........
```

That is the memory: it begins at `80000000`, and has `10000000` bytes, 256 MiB.

## A box made of a list

U-Boot is the program that starts many of these boards, as GRUB does on a PC. Its authors needed a box for a kernel, a device tree and the first file system. They had a format that keeps names and bytes in a tree and a program that writes it, so they used that. The result is the **FIT image**, a device tree in which the properties are whole files:

```console
$ pparse hunt image.itb
image.itb                                       fdt, sure
  images/kernel-1                               gzip, sure
  images/settings                               json, sure
  images/fdt-1                                  fdt, sure
# 4 sure, 0 likely, 0 weak; 3 places looked at, 2132 bytes skipped
```

An image is an `entry` with what the tree says about it:

```console
$ pparse parse image.itb --depth 1 | grep entry | cut -d'"' -f1-20
  property @1:272+8 = 40003([["name", "images/kernel-1/entry"], ["cells", [0, 2148007936]]])
  entry @1:1408+63 = 40003([["name", "images/kernel-1"], ["description", "A text"], ["type", "kernel"], ["arch", "arm64"], ["os", "linux
  entry @1:1472+21 = 40003([["name", "images/settings"], ["description", "Settings"], ["type", "firmware"], ["arch", "arm64"], ["compression", "none
  entry @1:1496+636 = 40003([["name", "images/fdt-1"], ["description", "The board"], ["type", "flat_dt"], ["arch", "arm64"], ["compression", "none
```

The property `data` can have the bytes. Or it isn't there, and there are two numbers, `data-size` and `data-offset`, that lead to a place behind the tree. `mkimage -E` writes it so, because U-Boot can then read the small tree first and load only what it needs. For you there is no difference, since the path to an image is the same:

```console
$ pparse get 'image.itb#ns+fit:/images/settings' --bytes
{"model": [1, 2, 3]}
$ pparse get 'image.itb#ns+fit:/images/fdt-1#ns+fdt:/model' --bytes | tr -d '\0'
A board that nobody built
```

The second one goes through the box into the device tree inside.

### What the checksums prove

Each image has its hashes beside it. pparse compares CRC-32 and SHA-256, and a wrong one is an error at the image. The others, such as SHA-1, are named in `unchecked`.

A right hash says that the image is complete, and nothing about who made it: whoever changes the image can change the hash. For that there are signatures. pparse lists them in `signatures` and doesn't verify them, for which it would need the maker's key.

## A chip without a table

A disk has its table at a place where everybody looks. A flash chip has none. The first bytes are the boot loader, since the processor starts there, and what comes after it is an agreement between the people who built the device. So how can anybody divide a dump of such a chip?

The kernel has the same question when it starts. The usual answer is that the boot loader tells it, in a text. `nor.bin` is a chip of 40 KiB, made by a script, and it has that text:

```console
$ strings -n 12 nor.bin | grep -m1 mtdparts
mtdparts=mtdparts=spi0.0:4k(u-boot)ro,8k(env),8k(kernel),4k(dtb)ro,-(data)
```

Read it from left to right: 4 KiB for U-Boot, then 8 KiB, and so on, and the last part has what is left. `ro` is read-only. pparse finds the text, checks that the sizes fit the dump, and then goes into each part:

```console
$ pparse hunt nor.bin
nor.bin                                         mtd, sure
  env                                           uboot_env, sure
  kernel                                        uimage, sure
    0                                           gzip, sure
  dtb                                           fdt, sure
  data                                          json, sure
# 6 sure, 0 likely, 0 weak; 1 places looked at, 36859 bytes skipped
$ pparse get 'nor.bin#dev+mtd:/?id.name=kernel#ns+uimage:/0#dat+gzip:/' --bytes | head -1
This is where a kernel would be.
```

Newer devices have the same list in the device tree, with the word `fixed-partitions`, and that works as well.

This is weaker than a partition table, because it's only a text that happens to be on the chip. If the sizes don't fit, or nothing in the parts begins as it should, a hunt doesn't believe it. You can still ask with `--parser mtd`, which lists all descriptions that it found.

Some makers do put a table on their chips, and then nobody has to guess. pparse reads those of the ESP32, of Qualcomm and of RedBoot. `esp32.bin` is what the small controllers in lamps and doorbells have:

```console
$ pparse hunt esp32.bin
esp32.bin                                       mtd (esp32), sure
  model                                         json, sure
# 2 sure, 0 likely, 0 weak; 1 places looked at, 24576 bytes skipped
$ pparse parse esp32.bin --parser mtd --depth 1 | grep entry
  entry @1:36864+4096 = 40003([["index", 0], ["name", "nvs"], ["type", "nvs"]])
  entry @1:40960+4096 = 40003([["index", 1], ["name", "phy_init"], ["type", "phy"]])
  entry @1:45056+4096 = 40003([["index", 2], ["name", "factory"], ["type", "factory"]])
  entry @1:49152+8192 = 40003([["index", 3], ["name", "model"], ["read_only", true], ["encrypted", true], ["type", [1, 64]]])
```

The table is at `8000`. A model on such a chip is usually in a partition of its own, with a type that only its maker knows.

### Blocks that move: UBI

A block of NAND flash can be erased some thousand times, and then it's worn out. If a file system wrote its list of files to the same place each time, that place would die first. **UBI** (unsorted block images, in Linux since 2006) hides this. It gives out numbered blocks, and moves them around on the chip so that all of them age alike. So a dump of the chip has the pieces of each volume in no order at all.

Every block on the chip begins with two headers. The first says how often the block was erased, and the second which block of which volume it is:

```console
$ xxd -s 8192 -l 32 chip.ubi
00002000: 5542 4923 0100 0000 0000 0000 0000 0004  UBI#............
00002010: 0000 0200 0000 0400 0000 1234 0000 0000  ...........4....
$ xxd -s 8704 -l 48 chip.ubi
00002200: 5542 4921 0101 0005 7fff efff 0000 0001  UBI!............
00002210: 0000 0000 0000 0000 0000 0000 0000 0000  ................
00002220: 0000 0000 0000 0000 0000 0000 0000 0002  ................
```

This block was erased 4 times. The second header is of the volume `7fffefff`, which has the names of the others. pparse reads the headers of all blocks, and then it knows where everything is:

```console
$ pparse parse chip.ubi --depth 1 | cut -c1-175
node @1:0+81920 = 40003([["version", 1], ["image", 4660], ["block_size", 8192], ["data_size", 7168], ["blocks", 10], ["free", 1], ["old", 2], ["damaged", 0], ["erased", [3, 12
  entry = 40003([["index", 0], ["name", "rootfs"], ["type", "dynamic"], ["size", 35840], ["blocks", 5], ["written", 3]])
    data @2:0+35840
  area = 40003([["area", "unused"], ["index", 1]])
  entry = 40003([["index", 2], ["name", "model.json"], ["type", "static"], ["size", 13904], ["blocks", 2], ["written", 2]])
    data @3:0+13904
      node @3:0+13904
$ pparse get 'chip.ubi#dev+ubi:/?id.name=rootfs' --bytes | head -n 2
line 0
line 1
```

The first volume has five blocks, but only three were ever written. The others read as `ff`, as they would on the device.

*What if two blocks say that they are the same one?* Then UBI was interrupted while it replaced a block. Each block has a number that counts up, and the higher one is right, unless it's a copy whose checksum is wrong: then the power failed before it was finished, and the older one still counts. `chip.ubi` has one case of each, which are the two in `old`.

Some dumps of NAND chips have a few **spare bytes** behind each page, mostly checksums. Then no header is where UBI expects it. pparse finds out how long a page is, and takes them away first. `chip.nand` is the same chip as `chip.ubi`:

```console
$ pparse parse chip.nand --depth 0
node @1:0+84480 = 40003([["page_size", 2048], ["spare_size", 64], ["pages", 40]])
  entry = 40003([["index", 0], ["size", 81920]])
    data @2:0+81920
      node @2:0+81920
$ pparse get 'chip.nand#dev+nand:/?id.index=0#dev+ubi:/?id.name=rootfs' --bytes | head -n 1
line 0
```

*How does it know the length?* A maker marks a bad block in the first two spare bytes, so in all good ones they're `ff`. Only one size puts `ff ff` at the right place in every page. If none does, you can say it yourself: `--parser nand-2048-64`.

### The variables of U-Boot

The text was in the **environment**, the settings of U-Boot. It's a list of names and values:

```console
$ pparse get 'nor.bin#dev+mtd:/?id.name=env#ns+uboot-env:/bootcmd' --bytes
bootm 0x9f003000
$ pparse get 'nor.bin#dev+mtd:/?id.name=env#ns+uboot-env:/bootdelay' --bytes
1
$ pparse get 'nor.bin#dev+mtd:/?id.name=env#ns+uboot-env:/[old]/bootdelay' --bytes
3
```

There are two copies, so that a device that loses power while it writes still has one that works. Each has a flag that counts up, and the higher one is current. pparse shows the current copy, and with `[old]/` what the other one had: here somebody changed `bootdelay` from 3 to 1.

An environment has no mark at all. pparse can find it because it begins with a CRC-32, and no other bytes are likely to have a right one.

### The older images

`kernel` is a **legacy image**, U-Boot's format before FIT: 64 bytes in front of the data, which begin with `27 05 19 56`. They have a name, the processor, the compression, and two checksums, one for the header and one for the data. Few formats are so easy to find: the header says how long the image is, and proves it.

The images of phones have a chapter of their own, "Android images".

## What to remember

A device tree is a list of the hardware, and `ns+fdt` reads one property of it. A FIT image is the same format with files in it, and `ns+fit` gives one of them. The tree says where each part is, and the hashes say whether it's complete.

A dump of a whole chip has no table, but often a text that divides it, and `dev+mtd` follows it. `pparse hunt` finds that text, and also what lies outside of any partition.
