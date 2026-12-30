# Disks and what divides them

A model doesn't always come as a file. Sometimes you get the disk it was on: the SD card of a camera, the image of a virtual machine, the copy that somebody made of a laptop. This chapter shows how pparse goes from such an image to the files on it, and begins with the first step, the table that divides a disk into partitions.

> **The question.** You have 64 GB in one file called `backup.img`. Where in it does anything begin?

## A disk is a file

To a computer, a disk is a long row of **sectors**, mostly of 512 bytes, which are numbered from 0. Copy them one after another into a file and you have an **image**. Nothing is added, so the byte at 1,048,576 of the image is the first byte of sector 2,048.

Disks are divided into **partitions**, so that Windows and Linux, or a system and its data, can share one. The list of partitions has to be somewhere where everybody looks. That's sector 0.

## The old table: MBR

`mbr.img` is a disk that a script made for this chapter. It has 64 sectors, which is 32 KB, and real ones have a few hundred million. Its first sector ends like this:

```console
$ xxd -s 440 -l 72 mbr.img
000001b8: 3d2c 1b0a 0000 80fe ffff 83fe ffff 0400  =,..............
000001c8: 0000 0800 0000 0000 0000 0000 0000 0000  ................
000001d8: 0000 0000 0000 00fe ffff 82fe ffff 0c00  ................
000001e8: 0000 0400 0000 00fe ffff 05fe ffff 1000  ................
000001f8: 0000 3000 0000 55aa                      ..0...U.
```

At `1fe`, the last two bytes are `55 aa`. This is the mark that a computer looks for before it starts from a disk. In front of them are four rows of 16 bytes, from `1be` on, and that's the whole table. A row has a byte that says whether to start from here (`80`), a type (`83` is Linux), the first sector and the number of sectors. The
first row says: 8 sectors from sector 4 on.

This table is part of the **MBR**, the master boot record. The rest of the sector is a small program, which the computer runs without asking.

*Four rows, so four partitions?* That's what people asked in the 1980s, too. The answer was to let one of the four be a box with others in it, the **extended partition**. Its first sector is again a table. That has one partition, and a row that leads to the next table. pparse follows the chain:

```console
$ pparse parse mbr.img --depth 1 | cut -c1-120
node @1:0+32768 = 40003([["signature", "0a1b2c3d"], ["sector_size", 512], ["parts", 6]])
  area @1:446+66 = 40003([["area", "table"]])
  entry @1:2048+4096 = 40003([["index", 1], ["type", 131], ["type_name", "linux"], ["active", true]])
    node @1:2048+4096
  area = 40003([["area", "unused"], ["index", 2]])
  entry @1:6144+2048 = 40003([["index", 3], ["type", 130], ["type_name", "linux-swap"]])
  entry = 40003([["index", 4], ["type", 5], ["type_name", "extended"], ["offset", 8192], ["size", 24576]])
  entry @1:9216+4096 = 40003([["index", 5], ["type", 131], ["type_name", "linux"]])
    node @1:9216+4096
  entry @1:14336+2048 = 40003([["index", 6], ["type", 11], ["type_name", "fat32"]])
  entry @1:17408+15360 = 40003([["index", 7], ["type", 142], ["type_name", "linux-lvm"]])
    node @1:17408+15360
  area @1:0+446 = 40003([["area", "boot"]])
  area @1:8192+512 = 40003([["area", "table"]])
  area @1:13312+512 = 40003([["area", "table"]])
  area @1:16384+512 = 40003([["area", "table"]])
  area @1:512+1536 = 40003([["area", "gap"]])
  area @1:8704+512 = 40003([["area", "gap"]])
  area @1:13824+512 = 40003([["area", "gap"]])
  area @1:16896+512 = 40003([["area", "gap"]])
```

Child number 4 is the box, and it has no bytes of its own here. Numbers 5, 6 and 7 were in it. These are the numbers that Linux uses, so number 5 is what it calls `/dev/sda5`. An `area` is anything that isn't a partition: the tables, the small program, and the **gaps**, which are worth a look because boot loaders are kept there, and other
things that shouldn't be seen.

The numbers of sectors have 32 bits. With 512 bytes each, that's 2 TiB, and the reason why there is a second kind of table.

## The new table: GPT

**GPT** has a row of 128 bytes for each partition, and usually room for 128 of them. Each partition has a number of 16 bytes that no other one in the world has, a **GUID**, and a name in plain words:

```console
$ pparse parse gpt.img --depth 1 | cut -c1-200
node @1:0+49152 = 40003([["guid", "5b0f6c2e-7d1a-4c0b-9a35-2f6e1d4c8b70"], ["sector_size", 512], ["parts", 3], ["first", "right"], ["second", "right"]])
  area @1:512+16896 = 40003([["area", "table"]])
  entry @1:20480+2048 = 40003([["index", 1], ["guid", "5e2a9a6c-1f08-4b7d-8c41-0d52aa77f19b"], ["type", "c12a7328-f81f-11d2-ba4b-00a0c93ec93b"], ["type_name", "efi-system"], ["label", "EFI system"], [
  entry @1:24576+3072 = 40003([["index", 2], ["guid", "a3c1f0de-93b7-4c55-b0a1-7e4f2d9c6812"], ["type", "0fc63daf-8483-4772-8e79-3d69d8477de4"], ["type_name", "linux"], ["label", "root"]])
    node @1:24576+3072
  area = 40003([["area", "unused"], ["index", 3]])
  entry @1:27648+1024 = 40003([["index", 4], ["guid", "0b9d7c64-52e8-4f2a-a1c3-6d5e4f3a2b19"], ["type", "11111111-2222-3333-4444-555555555555"], ["label", "Daten ☃ 🐍"], ["attributes", 1152921504606846
    node @1:27648+1024
  area @1:0+512 = 40003([["area", "table"]])
  area @1:32256+16896 = 40003([["area", "table"], ["copy", true]])
  area @1:17408+3072 = 40003([["area", "gap"]])
  area @1:22528+2048 = 40003([["area", "gap"]])
  area @1:28672+3584 = 40003([["area", "gap"]])
```

Two things in it were made by people who had lost a table before. The table has a checksum, so a wrong byte is noticed. And there is a second one, in the last sectors of the disk. Here is what pparse says when the first one was overwritten:

```console
$ (head -c 512 gpt.img; head -c 512 /dev/zero; tail -c +1025 gpt.img) > damaged.img
$ pparse parse damaged.img --depth 1 | cut -c1-150 | head -4
node @1:0+49152 = 40003([["guid", "5b0f6c2e-7d1a-4c0b-9a35-2f6e1d4c8b70"], ["sector_size", 512], ["parts", 3], ["first", "missing"], ["second", "right
  ! malformed: the first table is damaged or missing: this is the one at the end
  area @1:32256+16896 = 40003([["area", "table"], ["copy", true]])
  entry @1:20480+2048 = 40003([["index", 1], ["guid", "5e2a9a6c-1f08-4b7d-8c41-0d52aa77f19b"], ["type", "c12a7328-f81f-11d2-ba4b-00a0c93ec93b"], ["typ
```

The partitions are the same. The root says which table is right, and has an error, so you can't miss that something was wrong with this disk.

Sector 0 of a disk with GPT has an MBR, too. It has a single partition of the type `ee`, which covers everything. Old programs don't know this type and keep their hands off. pparse calls such a table `protective`, and reads the GPT.

> **Aside.** The two tables of one disk can be different, and each be right by its checksum. Then two programs see two different disks. pparse reads the first one, as Linux does, and says `differs`.

## A path to a file on a disk

A partition is chosen with `dev+mbr` or `dev+gpt`, by its number or its GUID. After that it goes on as with any other file. The second partition of `gpt.img` isn't a file system but, for the sake of brevity, a ZIP:

```console
$ pparse get 'gpt.img#dev+gpt:/?id.index=2#ns+zip:/etc/hostname' --bytes
laptop
$ pparse get 'gpt.img#dev+gpt:/?id.guid=a3c1f0de-93b7-4c55-b0a1-7e4f2d9c6812#ns+zip:/a.json' --bytes
{"one": 1}
```

The number is short, and changes when somebody divides the disk anew. The GUID is long and stays.

You don't have to know any of this to look for something. `pparse hunt` goes through the table by itself, into each partition, and into the gaps:

```console
$ pparse hunt gpt.img
gpt.img                                         gpt, sure
  (part 2)                                      zip, sure
    a.json                                      json, sure
  (part 4)                                      json, sure
# 4 sure, 0 likely, 0 weak; 2 places looked at, 48640 bytes skipped
```

## Many disks as one: LVM

A partition can't be larger than its disk, and it is hard to make it longer when something lies behind it. Many Linux installations have a layer between that solves both. **LVM** takes whole disks or partitions, cuts them into **extents**, usually of 4 MB, and makes new volumes out of these. Which extents belong to which volume is written on each disk, as text:

```console
$ strings lvm-a.img | grep -A 13 'home {' | tail -14
home {
id = "volume-home-0000-0000-0000-0000-000000"
status = ["READ", "WRITE", "VISIBLE"]
flags = []
creation_time = 1714567830
creation_host = "laptop"
segment_count = 2
segment1 {
start_extent = 0
extent_count = 10
type = "striped"
stripe_count = 1	# linear
stripes = [
"pv1", 0
```

That is the volume `home` in the newest text on the disk. With every change LVM writes the whole text again, behind the last one, and the old ones stay until there is no room. pparse reads the newest, and lists the others as `history`:

```console
$ pparse parse lvm-a.img --depth 1 | cut -c1-140
node @1:0+102400 = 40003([["uuid", "diskA0-0000-0000-0000-0000-0000-000000"], ["size", 102400], ["group", "laptop"], ["group_uuid", "group0-
  area @1:0+4608 = 40003([["area", "table"]])
  entry @1:16384+49152 = 40003([["index", 1], ["name", "laptop/root"], ["uuid", "volume-root-0000-0000-0000-0000-000000"], ["size", 49152],
    node @1:16384+49152
  entry = 40003([["index", 2], ["name", "laptop/home"], ["uuid", "volume-home-0000-0000-0000-0000-000000"], ["size", 65536], ["type", "linea
    ! truncated: 40960 of 65536 bytes are on the volume diskB0-0000-0000-0000-0000-0000-000000, which is not here (--volumes gives it)
    data @2:0+65536
  entry = 40003([["index", 3], ["name", "laptop/fast"], ["uuid", "volume-fast-0000-0000-0000-0000-000000"], ["size", 16384], ["type", "strip
    ! truncated: 8192 of 16384 bytes are on the volume diskB0-0000-0000-0000-0000-0000-000000, which is not here (--volumes gives it)
    data @3:0+16384
      node @3:0+16384
  area @1:4608+11776 = 40003([["area", "metadata"]])
  area @1:98304+4096 = 40003([["area", "gap"]])
```

The group is called `laptop` and has two disks, but this is only the first of them. `root` lies on it as a whole. `home` and `fast` are partly on the other one: `complete` is false, and the error says how much is missing and the UUID of the disk that has it.

What is here can be read. What isn't is an error, and not a zero:

```console
$ pparse get 'lvm-a.img#dev+lvm:/?id.name=laptop/root#ns+vfat:/HELLO.TXT' --bytes
hello
$ pparse get 'lvm-a.img#dev+lvm:/?id.name=laptop/home' --bytes | wc -c
pparse: only 0 of 65536 bytes are there: these bytes are on the volume diskB0-0000-0000-0000-0000-0000-000000, which is not here (--volumes gives it)
0
$ pparse get 'lvm-b.img#dev+lvm:/?id.name=laptop/home#ns+vfat:/HELLO.TXT' --bytes
hello
```

`home` begins on the second disk. So the second one alone is enough to list its files, and to read those that aren't on the first.

If you have both disks, name the other one with `--volumes`. The order doesn't matter, and the other disk can be a partition: `--volumes 'disk.img#dev+gpt:/?id.index=3'`.

```console
$ pparse get 'lvm-a.img#dev+lvm:/?id.name=laptop/home' --volumes lvm-b.img --bytes | wc -c
65536
```

*And if you have a folder full of images?* The names of the files say nothing about which ones belong together. But every disk has the UUID of its group, and a hunt compares those:

```console
$ mkdir found-disks && cp lvm-a.img lvm-b.img found-disks/
$ pparse hunt found-disks | grep -A 6 group
  group: lvm-a.img: lvm, with 1 file
  lvm-a.img with lvm-b.img: opened together, and pparse get needs --volumes for what follows
    laptop/home
      @0                                        vfat, sure, 63488 bytes
        readme.md                               markdown, named (Markdown text); only by its extension
        Größe ☃ 🐍.json                          json, sure
        docs/deep/pieces.json                   json, sure
$ rm found-disks/lvm-b.img
$ pparse hunt found-disks | grep -A 1 group
  group: lvm-a.img: lvm, with 0 of 1 file
    diskB0-0000-0000-0000-0000-0000-000000: missing
```

In the first hunt both disks are there, so pparse opens them together, and looks into the volumes that neither has alone. The paths of what it finds there need `--volumes` with the other disk. The second hunt says which disk is missing. If two images say that they are the same disk, one is a copy, and the hunt can't know which one is right. It lists both, and uses neither.

### Volumes that need to be worked out

So far a logical volume was a list of extents. LVM can do more. It can keep the same bytes on two disks (a **mirror**, or RAID 1), or add parity, so that one disk can fail (RAID 5). It can also give out more room than there is (a **thin pool**). `lvm-kinds.img` has one of each, all on a single disk, which would be pointless in real life and is handy here:

```console
$ pparse parse lvm-kinds.img --depth 1 | grep entry | grep -v visible | sed 's/= .*"name", //; s/, ."uuid"[^]]*.//' | cut -c1-120
  entry "box/notes"], ["size", 4096], ["type", "raid1"], ["complete", true], ["crtime", 1714567830]])
  entry "box/five"], ["size", 49152], ["type", "raid5_ls"], ["complete", true], ["crtime", 1714567830]])
  entry "box/pool"], ["size", 20480], ["type", "thin-pool"], ["complete", true], ["crtime", 1714567830]])
  entry "box/home"], ["size", 65536], ["type", "thin"], ["complete", true], ["pool", "box/pool"], ["crtime", 1714567830]
  entry "box/before"], ["size", 65536], ["type", "thin"], ["complete", true], ["pool", "box/pool"], ["origin", "box/home
  entry @1:188416+16384 "box/var"], ["size", 16384], ["type", "linear"], ["complete", true], ["crtime", 1714567830]])
  entry "box/old"], ["size", 16384], ["type", "snapshot"], ["complete", true], ["origin", "box/var"], ["crtime", 1714567
```

Only `var` lies in one piece, and has a range (`@1:...`). For the others, there is a hidden volume for each part, which `grep -v` left out, and for each byte pparse has to work out where it is. For `five` that takes some arithmetic with the layout. For `home`, a thin volume, it takes a look into the tables of the pool, which have a row for each chunk that somebody wrote. A chunk without a row is zeros.

`before` is a snapshot of `home`: the tables of the two have the same places for all chunks that didn't change. `old` is a snapshot of an older kind. It keeps only the chunks that have changed since, and for the rest one has to read `var`. In a path, nothing of this shows:

```console
$ pparse get 'lvm-kinds.img#dev+lvm:/?id.name=box/home#ns+vfat:/HELLO.TXT' --bytes
hello
$ pparse get 'lvm-kinds.img#dev+lvm:/?id.name=box/before#ns+vfat:/HELLO.TXT' --bytes
HELLO
$ pparse get 'lvm-kinds.img#dev+lvm:/?id.name=box/old' --bytes | head -c 130
00000 what is here now
00001 what is here now
00002 what is here now
00003 what is here now
00004 whBEFORE IT! now
00005 what is h
```

*What if a disk of a RAID is missing?* With a mirror, one half is enough. If a half was away for a while, its superblock says so, and pparse reads the other one. With RAID 5, LVM would work out the missing bytes from the parity. pparse doesn't: those bytes are an error, and you can read the rest.

One kind needs care. A volume with a **cache** keeps its newest blocks on a faster disk, and pparse reads only the slow one. If the cache can have something newer, the entry says `stale: true`.

## The disk of a virtual machine

A virtual machine has a disk, too, and it is a file on the computer below. Most of a new disk of 200 GB is empty, and nobody wants to store that. So QEMU's format, **QCOW2**, cuts the disk into **clusters**, usually of 64 KB, and stores only those that somebody wrote. Two tables say where each one is. This one is a toy with clusters of 512 bytes:

```console
$ xxd -l 48 tiny.qcow2
00000000: 5146 49fb 0000 0003 0000 0000 0000 0000  QFI.............
00000010: 0000 0000 0000 0009 0000 0000 0000 be00  ................
00000020: 0000 0000 0000 0002 0000 0000 0000 0800  ................
$ pparse parse tiny.qcow2 --depth 1 | cut -c1-150
node @1:0+11776 = 40003([["variant", "qcow2"], ["version", 3], ["size", 48640], ["cluster_size", 512], ["compression", "deflate"], ["state", "clean"],
  entry = 40003([["index", 0], ["size", 48640]])
    data @2:0+48640
      node @2:0+48640
  entry = 40003([["index", 1], ["id", "1"], ["name", "before ☃"], ["size", 48640], ["crtime", 1714567830], ["crtime_ns", 500]])
    data @3:0+48640
      node @3:0+48640
  data @2:0+48640
```

`QFI` and `fb` are the mark, then comes version 3. At offset 24 is the size of the disk, `be00`, which is 48,640. The file itself has 11,776 bytes. pparse shows two entries, both with a whole disk as `data`. Number 0 is the disk as it is now, and number 1 is a **snapshot**: the disk as it was when somebody gave that moment a name.

`dev+qcow2` leads to the disk in the image, and from there on, the path goes on as before:

```console
$ pparse get 'tiny.qcow2#dev+qcow2:/#ns+vfat:/HELLO.TXT' --bytes
hello
$ pparse get 'tiny.qcow2#dev+qcow2:/?id.index=1#ns+vfat:/HELLO.TXT' --bytes
HELLO
```

The snapshot still has the old text. It costs little, since both disks share all clusters that are the same.

An image can also be built on another one, and store only what is different. It has the name of that file in `backing_file`. pparse shows the name and doesn't open the file: the name comes from whoever made the image, and could be that of any file on your computer. The bytes that are in the other file are an error, and not zeros. If you trust the name, give the file with `--volumes`. In a chain of several images, give all of them.

### VMware's way

VMware's format, **VMDK**, does the same with other words: a cluster is a **grain**. What is different is that the disk can be in several files, and that a text says which ones:

```console
$ grep -v '^$' split.vmdk | head -9
# Disk DescriptorFile
version=1
encoding="UTF-8"
CID=0123abcd
parentCID=ffffffff
createType="twoGbMaxExtentSparse"
# Extent description
RW 16 SPARSE "split-s001.vmdk"
RW 79 SPARSE "split-s002.vmdk"
$ pparse parse split.vmdk --depth 1 | cut -c1-150
node @1:0+278 = 40003([["variant", "descriptor"], ["type", "twoGbMaxExtentSparse"], ["size", 48640], ["cid", "0123abcd"], ["extents", 2]])
  entry = 40003([["index", 0], ["size", 48640]])
    ! truncated: 48640 of 48640 bytes are in split-s001.vmdk, split-s002.vmdk, which are not here (--volumes gives them)
    data @2:0+48640
  area = 40003([["area", "extent"], ["index", 0], ["type", "SPARSE"], ["access", "RW"], ["size", 8192], ["file", "split-s001.vmdk"]])
  area = 40003([["area", "extent"], ["index", 1], ["type", "SPARSE"], ["access", "RW"], ["size", 40448], ["file", "split-s002.vmdk"]])
  data @2:0+48640
```

As with LVM and QCOW2, pparse doesn't open files because a file names them. It says what is missing, and you give it:

```console
$ pparse get 'split.vmdk#dev+vmdk:/#ns+vfat:/HELLO.TXT' --volumes split-s001.vmdk --volumes split-s002.vmdk --bytes
hello
```

Here the order counts, and it is that of the text. If you don't have one of them, give an empty file in its place.

Most VMDKs that you will meet are in an `.ova` file, which is how virtual machines are passed around. That is a tar archive with a packed VMDK in it, and all of it is one path: `vm.ova#ns+tar:/vm-disk1.vmdk#dev+vmdk:/`.

## What can't be known

- **How large a sector is.** Some disks have sectors of 4,096 bytes. GPT shows it by the place of its header. An MBR says nothing, and pparse takes 512 unless only 4,096 make sense: `sector_size` in the root says what it took.
- **What is in a partition.** The type is what somebody once wrote there. pparse shows it as `type_name` and doesn't trust it: it looks at the bytes.
- **What is behind the end of an image that was cut.** The partitions are listed, each with the error `truncated`, and their beginning can be read.

## Summary

The image of a disk is its sectors, one after another. Sector 0 has the old table with four rows, whose last bytes are `55 aa`, and maybe a chain of more. Newer disks have GPT, with names, checksums and a copy at the end. pparse lists the partitions under the numbers that Linux uses, and with them the gaps between. So in `backup.img`, things
begin where the table says, and `pparse hunt` looks there and everywhere else. The disk of a virtual machine is in pieces in a file of its own, and `dev+qcow2` or `dev+vmdk` puts it together. `dev+lvm` does the same for the volumes that LVM makes of several disks, mirrors and snapshots included, and `--volumes` names the other disks.
