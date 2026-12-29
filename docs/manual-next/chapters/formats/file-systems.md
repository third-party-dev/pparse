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

## If something is wrong

Chains are the weak spot: one wrong number, and a file goes on in the middle of another. pparse remembers every cluster that it has given to a file. If one comes up a second time, the file gets the error `one of its clusters belongs to something else, or is there twice`, and the bytes up to there. The same check ends a chain that runs in a circle, and it's there for the blocks of ext4, too.

## Summary

A file system is a list of names, a list of blocks, and a list of what's free. pparse reads them and gives you each file under its path, in the right order, whether it's in one piece or in many. FAT follows a chain through a table, and exFAT does so only for files in pieces. ext4 has an inode for each file, with a list of blocks or of extents. What was deleted keeps its name for a while, and what's damaged is given up to the damage.
