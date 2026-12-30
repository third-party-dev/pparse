# File systems

A disk gives you bytes with numbers. You want `photos/cat.jpg`. What is in between is a **file system**, and this chapter shows how pparse reads some of them from an image, without the help of the system that wrote it, and without mounting anything.

> **The question.** Where on the disk is the file, if it isn't in one piece?

## What all of them do

A file system cuts its part of the disk into **blocks** of equal size, usually 4,096 bytes, and gives each a number. Then it needs three lists: which names there are, which blocks belong to each, and which are free. File systems differ in where they put these lists and in what happens if the power fails. For reading, that's nearly all there is to know.

pparse shows every file as an `entry`, with its whole path as its name, as it does for an archive:

```
disk.img#dev+gpt:/?id.index=2#ns+vfat:/photos/cat.jpg
```

If the blocks of a file lie in a row, the entry's range is that place on the disk. If not, the entry has a child `data`, whose bytes pparse puts together from the pieces. You don't notice a difference unless you look for it.

## FAT

**FAT** is from 1977 and is on every memory card, every USB stick, and the first partition of nearly every computer. It's named after its list of blocks, the *file allocation table*. The blocks are called **clusters** here.

`fat12.img` is a very small one, with 90 clusters of 512 bytes. The table is at 512, and has 12 bits for each cluster:

```console
$ xxd -s 512 -l 48 fat12.img
00000200: f8ff ffff ffff ff0f 0000 8000 ffaf 000b  ................
00000210: c000 0df0 ffff 0f01 1200 00ff ff00 0000  ................
00000220: 0000 0000 0000 0000 0000 0000 0000 0000  ................
```

Each number says which cluster comes next. To read a file you begin with the cluster that the directory names. Its number in the table leads to the next one, and so on, until a number says that this is the end. It's a treasure hunt in which each note says where the next note is.

`docs/deep/pieces.json` has 1,800 bytes, which need four clusters. The script that made the disk put them out of order:

```console
$ pparse parse fat12.img --depth 2 | grep -A 1 deep/pieces | cut -c1-150
  entry = 40003([["name", "docs/deep/pieces.json"], ["size", 1800], ["mtime", "2024-05-01 12:30:08"], ["atime", "2024-05-01"], ["crtime", "2024-05-01
    data @2:0+1800
$ pparse get 'fat12.img#ns+vfat:/docs/deep/pieces.json' --bytes | head -c 21
{"pieces": [1, 2, 3]}
```

The `@2` is a source that pparse made of the pieces, in the right order.

**Names.** An entry has room for 8 letters, 3 more for the kind of file, and no small letters. Longer names came with Windows 95, and had to be invisible to programs that didn't know them. So they're stored in extra entries, marked with a combination of attributes that made no sense until then, 13 letters in each, and the last part first. pparse shows the long name, and the short one beside it as `short_name`.

**Deleted files.** To delete a file, a system overwrites the first letter of its name with `e5` and gives its clusters back. The rest of the entry stays until somebody needs the place:

```console
$ pparse parse fat12.img --depth 2 | grep -A 2 deleted | cut -c1-130
  array = "deleted"
    entry = 40003([["name", "gone for good.txt"], ["size", 8], ["mtime", "2024-05-01 12:30:08"], ["atime", "2024-05-01"], ["crtime
    entry = 40003([["name", "_LD.TXT"], ["size", 4], ["mtime", "2024-05-01 12:30:08"], ["atime", "2024-05-01"], ["crtime", "2024-0
```

`_LD.TXT` was `OLD.TXT`. The other one had a long name, in which the first letter is still there. pparse gives you names and sizes, and doesn't claim to know the contents. Where the file began is known, but the way from cluster to cluster is gone with the table. `pparse hunt` looks through the free clusters, and finds what has a shape of its own.

**Times** are local. FAT doesn't say of which place, so pparse gives them as text, and doesn't pretend to know the moment.

> **Rule.** What the disk doesn't say is left out. That holds for a time zone as it does for a lost cluster.

## exFAT

A file on FAT can have 4 GB at most, since its length is a number of 32 bits. Memory cards outgrew that, and in 2006 **exFAT** came. The name is nearly all that the two share: the boot sector, the directories and the way to find free clusters are new. So pparse has a parser of its own for it.

exFAT tries not to use the table at all. If the clusters of a file lie in a row, the directory says so with one bit, and then only the first cluster and the length count. The table is there for files in pieces.

A second idea is easy to miss, and costs whoever reads the disk too simply. A file has two lengths, how long it is and how much of it was ever written:

```console
$ pparse parse exfat.img --depth 2 | grep -A 1 started | cut -c1-90
  entry = 40003([["name", "docs/started.bin"], ["size", 1800], ["valid_size", 800], ["mtim
    data @2:0+1800
$ pparse get 'exfat.img#ns+exfat:/docs/started.bin' --bytes | tail -c 1002 | xxd | head -2
00000000: 7373 0000 0000 0000 0000 0000 0000 0000  ss..............
00000010: 0000 0000 0000 0000 0000 0000 0000 0000  ................
```

A program asked for 1,800 bytes and wrote 800. On the disk, the clusters behind them still have what a deleted file left there. Windows and Linux show zeros for that part, and so does pparse: `@2` is a source that is made of 800 bytes of the disk and 1,000 zeros.

Everything has a checksum: the boot region, the table of capital letters, and the entries of each file. exFAT also says the time zone, so most times are numbers here, in seconds since 1970. An entry that has none gets text, as in FAT.

A deleted file only loses one bit in each of its entries. Its name is whole, then, and the checksum still fits, which tells pparse that nothing was written over them.

## ext2, ext3 and ext4

These three are what most Linux computers have on their disks, and they're one family: ext3 is ext2 with a journal, and ext4 is ext3 with a better way to say where a file is. pparse has one parser for them, `ext4`, and `variant` says which one it is.

The big difference to FAT is where a file's properties are. On FAT they're beside the name, in the directory. Here a directory is only a list of names with a number for each. The number leads to an **inode**, a record of 128 bytes or more that has the length, the owner, the permissions, the times, and the way to the blocks. Two names can have the same number, and that is all a **hard link** is:

```console
$ pparse parse ext4.img --depth 1 | grep 'hello.txt\|second' | cut -c1-70
  entry @1:39208+6 = 40003([["name", "hello.txt"], ["size", 6], ["mode
  entry = 40003([["name", "docs/link"], ["mode", 511], ["uid", 0], ["g
  entry = 40003([["name", "docs/second"], ["size", 6], ["mode", 416],
$ pparse get 'ext4.img#ns+ext4:/docs/second' --bytes
hello
```

The first name that pparse meets has the bytes. The other one is a `hardlink`, and a path to it leads to the first.

**Where a file is.** ext2 writes down the number of every single block. The first 12 are in the inode, and then come blocks full of numbers, and blocks full of numbers of such blocks. A file of 1 GB in blocks of 4 KiB needs 262,144 numbers. ext4 writes "from here, so many" instead, which is called an **extent**, and one of them covers up to 128 MB.

**Holes.** A program can write the first byte of a file and then one at 300,000. Neither file system stores the blocks in between: their numbers are 0, or no extent mentions them. Whoever reads them gets zeros. So does pparse, and `pparse hunt` steps over a hole and doesn't read it.

**Small files** can live in the inode itself on ext4, where the block numbers would be. Then the entry's range is inside of the table of inodes, and nothing is wrong with that.

ext4 knows about 40 features, each with a bit. pparse lists the ones that a disk uses in `features`. The bits are in three groups, and one group means "whoever doesn't know this must not read on". If pparse meets such a bit, it stops, and names it.

**The journal.** To write a file, a system has to change several blocks: the inode, the directory, the bitmap. If the power fails in between, they contradict each other. So ext3 and ext4 write all changes to a journal first, and to their places afterwards. After a crash, whatever is complete in the journal is written once more.

That matters if you have an image of a computer that was running. The blocks in their places are old, and the newest state is in the journal alone. pparse reads the journal first and uses its blocks in place of the old ones, without writing anything. `journal` says `replayed` then.

**Deleted files** are in the list `deleted` here, too, and some still have their bytes. ext2 leaves the block numbers in the inode. If the bitmap says that nobody has taken the blocks since, pparse gives you the file. ext3 and ext4 clear the numbers in most cases, and then only the name and the time are left.

The superblock is what everything begins with, so there are copies of it all over the disk. If the first one is damaged, pparse takes a copy and says so. You have to name the parser then, since the mark that it's recognized by may be gone, too: `--parser ext4`.

## ISO 9660

A disc is written once, from the inside out, and nothing on it changes. So **ISO 9660**, from 1988, needs no list of free blocks, no table and no inodes. A directory names each file with its first block and its length, and the file lies there in one piece. You could read it with a pencil.

What makes it difficult is the names. The standard allows eight capital letters, a dot, three more, and a version: `HELLO.TXT;1`. Nobody was happy with that, and two repairs are still in use:

- **Rock Ridge** comes from the world of Unix. It adds entries behind each name, in a place that the standard left for others: the real name, the owner, the permissions, links.
- **Joliet** comes from Microsoft. It adds a second set of directories, with names of up to 64 letters in UTF-16, that lead to the same files.

So one disc can have its files under three names each. pparse shows one of these views, the one that Linux would show, and lists them all:

```console
$ pparse parse tiny.iso --depth 1 | head -2 | cut -c1-100
node @1:0+96256 = 40003([["variant", "rock-ridge"], ["views", ["plain", "rock-ridge", "joliet"]], ["
  entry = 40003([["name", "docs"], ["mode", 493], ["uid", 1000], ["gid", 100], ["mtime", 1714559408]
$ pparse parse tiny.iso --depth 1 --parser iso9660-joliet | grep -c entry
7
```

*And if a file is in only one of the views?* Then a person with Windows sees it, and one with Linux doesn't. `tiny.iso` has such a file. pparse compares the views, and what only another one has is in the list `other_views`:

```console
$ pparse parse tiny.iso --depth 2 | grep -A 1 other_views | cut -c1-80
  array = "other_views"
    entry @1:67584+24 = 40003([["name", "Nur für Windows.txt"], ["size", 24], ["
$ pparse get 'tiny.iso#ns+iso9660-joliet:/Nur für Windows.txt' --bytes
only Windows shows this
```

**Sessions.** You can add to a CD that has room left. The old part can't change, so the new one, a **session**, has new directories that lead to old and new files. What was "deleted" is only no longer mentioned. pparse shows the newest session, and puts what it leaves out into `other_views`, too, with `session-1` for the first.

**Discs that start a computer** have a catalog of images, and each image is a small disk of its own, usually with FAT. Many are not in any directory. pparse calls them `[boot]/1-x86.img` and so on, and you can go into them as into any file:

```console
$ pparse parse tiny.iso --depth 1 | grep boot] | cut -c1-90
  entry @1:61440+2048 = 40003([["name", "[boot]/1-x86.img"], ["size", 2048], ["typeflag",
```

Nearly every image of a Linux installer goes one step further. The first 32 KiB of a disc belong to nobody, so there's room for a partition table, and the same bytes are a disc in a drive and a disk on a USB stick. pparse takes such an image for a disc, and `hybrid` in its root says that there's more. `installer.iso#dev+gpt:/?id.index=2` opens the other side.

### UDF: DVDs, Blu-ray discs, and Windows

ISO 9660 has a limit of 4 GiB for one extent of a file, and nothing on the disc can be changed. DVDs came with another file system, **UDF**. Installers of Windows use it, too, since one of their files is larger than that. `mount` calls it `udf`, and so does pparse:

```console
$ pparse parse tiny.udf --depth 1 | head -4 | cut -c1-150
node @1:0+192000 = 40003([["variant", "2.50"], ["partitions", ["physical", "metadata"]], ["label", "TINY"], ["volume", "TINY"], ["volume_set", "012345
  entry @1:134360+6 = 40003([["name", "hello.txt"], ["size", 6], ["mode", 420], ["uid", 1000], ["gid", 100], ["atime", 1714566608], ["atime_ns", 50000
  entry @1:180736+18 = 40003([["name", "Größe.txt"], ["size", 18], ["mode", 2541], ["uid", 1000], ["gid", 100], ["atime", 1714566608], ["atime_ns", 50
  entry = 40003([["name", "日本.json"], ["size", 1548], ["mode", 420], ["uid", 1000], ["gid", 100], ["atime", 1714566608], ["atime_ns", 500000000], ["mt
$ pparse get 'tiny.udf#ns+udf:/docs/deep/file.txt' --bytes
three levels
```

Many discs have **both file systems**, with one copy of the files. Some have only a text file in the ISO 9660 half, which says that this disc needs UDF. That's why pparse opens such a disc as UDF. If you want to see the other half, ask for it by name: `disc.iso#ns+iso9660:/`.

*Why does the root say `physical` and `metadata`?* A block number in UDF doesn't lead to the disk directly. It leads through a partition, and there are four kinds of them. On a disc that can be written only once, a table says where the newest copy of each block is. On one that wears out, a table says which blocks were replaced. A Blu-ray
disc has all its directories in one large file, so that the drive doesn't have to jump. pparse follows all of these, and you only notice it in the root.

### Sectors as they are on the disc

A sector on a CD has 2,352 bytes. A program gets 2,048 of them, and the others are there to find the sector and to repair scratches. An `.iso` file has only the 2,048. A `.bin` file has everything, and it can also have tracks of music, which an `.iso` can't.

```console
$ xxd -l 32 cd.bin
00000000: 00ff ffff ffff ffff ffff ff00 0002 0001  ................
00000010: 0000 0000 0000 0000 0000 0000 0000 0000  ................
$ pparse parse cd.bin --depth 1 | cut -c1-120
node @1:0+138768 = 40003([["sector_size", 2352], ["sectors", 59], ["first", 0], ["tracks", 2]])
  area = 40003([["area", "table"]])
  entry = 40003([["index", 1], ["type", "data"], ["mode", "mode1"], ["first", 0], ["sectors", 47], ["offset", 0], ["size
    data @2:0+96256
      node @2:0+96256
  entry @1:110544+28224 = 40003([["index", 2], ["type", "audio"], ["first", 47], ["sectors", 12], ["offset", 110544], ["
```

Each sector of data begins with a mark, and then says its own address, 00:02:00 for the first one, and its mode, `01`. pparse finds the tracks by these marks, takes 2,048 bytes out of each sector, and gives them to the next parser as if they lay in a row:

```console
$ pparse get 'cd.bin#dev+rawcd:/?id.index=1#ns+iso9660:/hello.txt' --bytes
hello
$ pparse get 'cd.cue#ns+cue:/02' --bytes | wc -c
28224
```

The second command goes through a **cue sheet**, a text file that comes with many images and names their tracks.

## SquashFS: a packed file system

The software in a router has to fit into a few megabytes, and nobody writes to it. **SquashFS**, from 2002, is made for that. Everything in it is compressed: the files, and also the names, the inodes and the owners. You also find it in snaps, in AppImages, and on discs that start a Linux.

A ZIP file is compressed, too. But to read the last byte of a file in a ZIP, you unpack all that is before it. SquashFS packs each block of a file by itself, 128 KiB by default, so any place can be reached at once. The ends of files, which don't fill a block, are collected in shared blocks, the **fragments**.

`squashfs.img` has blocks of 4 KiB:

```console
$ pparse parse squashfs.img --depth 1 | head -1 | cut -c1-140
node @1:0+12360 = 40003([["version", "4.0"], ["compression", "gzip"], ["block_size", 4096], ["inodes", 13], ["fragments", 1], ["size", 12360
$ pparse parse squashfs.img --depth 2 | grep -A 1 'hundred.txt"\], \["size' | cut -c1-90
  entry = 40003([["name", "docs/a hundred.txt"], ["size", 28890], ["mode", 416], ["uid", 1
    data @5:0+28890
$ pparse get 'squashfs.img#ns+squashfs:/docs/a%20hundred.txt' --bytes | tail -n 1
line 2999
$ pparse get 'squashfs.img#ns+squashfs:/pieces.json#ns+json:/pieces/3'
int @4:21+1 = 3
```

The file has 28,890 bytes, and the whole image has 12,360 in use. Its bytes are at `@5`, a source that pparse has made but not filled: a block is unpacked when somebody reads it.

There are six compressions, and pparse reads all of them. Before 2009 there were versions 1 to 3, which old routers still have. pparse names the version and the size of such an image and reads no more. Some makers changed the first four bytes or the compression to their liking, and those images aren't recognized.

The tables are at the end. If an image is cut, there's no list of files left, and pparse can only say so. `pparse hunt` still finds what lies unpacked in it.

## UBIFS: nothing is written twice

A flash chip can't change a byte in place. It has to erase a whole block first, and a block survives that only some thousand times. In a phone or a router without a real disk, [UBI](firmware.md) spreads this wear over the chip, and **UBIFS** is the file system on top.

It never changes anything. If a file gets a new line, the new block of the file is written to a free place, and with it a number that counts up. The old block stays where it was until its erase block is needed. Everything on the chip is such a **node**: a name, an inode, or up to 4 KiB of a file.

*How does anybody find the newest ones?* With an index, a tree that leads from a file to its nodes. It would be slow to write a new one for each change, so UBIFS only notes in a log which erase blocks have got new nodes. If the power fails, Linux reads those nodes again at the next start. pparse does the same, but writes nothing.

`journal.ubifs` is such a file system. Its index knows a file `docs/old.txt` and a `docs/lines.txt` with 10,890 bytes. After that, the first one was deleted, the second one was cut to 5,000 bytes, and `docs/new.json` was written:

```console
$ pparse parse journal.ubifs --depth 1 | head -1 | cut -c1-300
node @1:0+131072 = 40003([["version", 4], ["uuid", "00010203-0405-0607-0809-0a0b0c0d0e0f"], ["compression", "zlib"], ["block_size", 4096], ["erase_size", 8192], ["size", 131072], ["features", []], ["state", "dirty"], ["journal", "replayed"]])
$ pparse parse journal.ubifs --depth 1 | grep -o '"docs/[a-z.]*"\], \["size", [0-9]*'
"docs/empty"], ["size", 0
"docs/holes"], ["size", 12292
"docs/new.json"], ["size", 829
"docs/second"], ["size", 6
"docs/lines.txt"], ["size", 5000
$ pparse get 'journal.ubifs#ns+ubifs:/docs/new.json#ns+json:/one'
array @3:8+9
  int @3:9+1 = 1
  int @3:12+1 = 2
  int @3:15+1 = 3
```

If the index itself is damaged, pparse reads every node on the chip and takes the newest of each. The root says so with an error, because a file that was deleted long ago can come back that way.

### JFFS2: no index at all

Before UBIFS there was **JFFS2**, from 2001, which you still find in small devices. It writes nodes one after another as well, but keeps no index. Whoever opens it has to read the whole chip to learn which files there are. For a chip of 8 MB that's bearable, and for one of 512 MB it isn't, which is why UBIFS was made.

`used.jffs2` is a chip on which files were changed. In a dump of its first bytes there's no name and no size of the file system, only the mark `19 85` and a node of 12 bytes that says that the block was erased. The next node is a name:

```console
$ xxd -l 64 used.jffs2
00000000: 1985 2003 0000 000c f060 dc98 1985 e001  .. ......`......
00000010: 0000 0033 2d2e bc71 0000 0004 0000 0009  ...3-..q........
00000020: 0000 0014 6632 35d0 0b00 0000 6302 9d29  ....f25.....c..)
00000030: 5c7e f086 6368 616e 6765 642e 7478 74ff  \~..changed.txt.
$ pparse parse used.jffs2 --depth 1 | head -1
node @1:0+32768 = 40003([["byte_order", "big"], ["erase_size", 8192], ["records", 59], ["damaged", 0]])
$ pparse get 'used.jffs2#ns+jffs2:/docs/changed.txt' --bytes | tail -c 40
508
line 509
line 510
line 511
linew end
```

Each node of a file has a version. `docs/changed.txt` has four of them: two with its first 8,192 bytes, one with 3,000 bytes written over the middle, and one with the last 7. pparse lays them over one another in that order, so the newest is on top. If the newest one is damaged, you see an older one, and the root says that this can be so.

*Is `19 85` a year or a number?* It's a number of 16 bits in the byte order of the device. A chip from a little-endian one begins with `85 19`.

### YAFFS2: who owns this page?

The first Android phones used **YAFFS2**. It has no list of blocks either, and not even a mark at its beginning. NAND flash has a few extra bytes behind each page, the **spare bytes**, which are meant for checksums. YAFFS2 uses them to say to which file the page belongs. It writes four numbers: one that counts up with each erased block, the number of the file, which piece of it this is, and how many bytes are used.

Here are those of a page of `used.yaffs2`. The page has 2,048 bytes and 64 spare ones, and this is the third page, so its spare bytes begin at 2 × 2,112 + 2,048 = 6,272:

```console
$ xxd -s 6272 -l 20 used.yaffs2
00001880: ffff 0010 0000 0401 0000 0100 0000 0008  ................
00001890: 0000 ffff                                ....
```

After two bytes `ff`, which say that the block isn't a bad one, there are four numbers: `1000`, `104`, `2`, `800`. In decimal, this is piece 2 of file 260, with 2,048 bytes. Piece 0 of a file is its **header**, with its name, its owner and its size. Whoever has read the spare bytes of all pages knows all files:

```console
$ pparse parse used.yaffs2 --depth 0 | head -1
node @1:0+101376 = 40003([["variant", "yaffs2"], ["byte_order", "little"], ["page_size", 2048], ["spare_size", 64], ["tags", 2], ["pages", 34], ["damaged", 0]])
$ pparse get 'used.yaffs2#ns+yaffs2:/hello.txt' --bytes
hello
$ pparse get 'used.yaffs2#ns+yaffs2:/docs/deleted.txt' --bytes
gone
```

The last one was deleted. Its pages are there until their block is erased, so pparse lists it under `deleted`.

*And if the dump has no spare bytes?* Many programs leave them out. Then the names and sizes are still there, but nobody can say which page belongs to which file. pparse shows the names, and an error that says why there's nothing in them.

## If something is wrong

Chains are the weak spot: one wrong number, and a file goes on in the middle of another. pparse remembers every cluster that it has given to a file. If one comes up a second time, the file gets the error `one of its clusters belongs to something else, or is there twice`, and the bytes up to there. The same check ends a chain that runs in a circle, and it's there for the blocks of ext4, too.

## Summary

A file system is a list of names, a list of blocks, and a list of what's free. pparse reads them and gives you each file under its path, in the right order, whether it's in one piece or in many. FAT follows a chain through a table, and exFAT does so only for files in pieces. ext4 has an inode for each file, with a list of blocks or of extents. A disc has every file in one piece, but up to three names for it. SquashFS packs each block, and its tables, too. UBIFS, JFFS2 and YAFFS2 never change a block, so the newest one counts. What was deleted keeps its name for a while, and what's damaged is given up to the damage.
