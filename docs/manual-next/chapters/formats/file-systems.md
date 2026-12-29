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

## If something is wrong

Chains are the weak spot: one wrong number, and a file goes on in the middle of another. pparse remembers every cluster that it has given to a file. If one comes up a second time, the file gets the error `one of its clusters belongs to something else, or is there twice`, and the bytes up to there. The same check ends a chain that runs in a circle.

## Summary

A file system is a list of names, a list of blocks, and a list of what's free. pparse reads them and gives you each file under its path, in the right order, whether it's in one piece or in many. FAT follows a chain through a table. What was deleted keeps its name for a while, and what's damaged is given up to the damage.
