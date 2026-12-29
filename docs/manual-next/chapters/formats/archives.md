# ZIP and tar

ZIP and tar put many files into one, and a good part of all model formats are archives underneath, PyTorch's among them. This chapter shows how both are built, and why two programs can see different things in the same ZIP.

> **The question.** How do you put many files into one, so that you can get a single one back out without reading all the others?

## Two ways to pack

There are two answers, and both are in daily use.

You can put a label on every parcel, and load them into the van one after another. Whoever unloads it reads the first label, sets the parcel down, reads the second. That's **tar**. It was made for magnetic tape, where you couldn't jump back and forth anyway.

Or you can put on labels *and* hang a list on the back door: *lamp, front left; books, behind the sofa.* Whoever comes looks at the list first, and walks straight to the books. That's **ZIP**.

We'll pack the same two files both ways: `a.txt` with `hello`, and `b.txt` with `world`.

## ZIP, all 204 bytes

```console
$ xxd -g1 toy.zip
00000000: 50 4b 03 04 14 00 00 00 00 00 00 00 21 00 86 a6  PK..........!...
00000010: 10 36 05 00 00 00 05 00 00 00 05 00 00 00 61 2e  .6............a.
00000020: 74 78 74 68 65 6c 6c 6f 50 4b 03 04 14 00 00 00  txthelloPK......
00000030: 00 00 00 00 21 00 43 11 77 3a 05 00 00 00 05 00  ....!.C.w:......
00000040: 00 00 05 00 00 00 62 2e 74 78 74 77 6f 72 6c 64  ......b.txtworld
00000050: 50 4b 01 02 14 03 14 00 00 00 00 00 00 00 21 00  PK............!.
00000060: 86 a6 10 36 05 00 00 00 05 00 00 00 05 00 00 00  ...6............
00000070: 00 00 00 00 00 00 00 00 80 01 00 00 00 00 61 2e  ..............a.
00000080: 74 78 74 50 4b 01 02 14 03 14 00 00 00 00 00 00  txtPK...........
00000090: 00 21 00 43 11 77 3a 05 00 00 00 05 00 00 00 05  .!.C.w:.........
000000a0: 00 00 00 00 00 00 00 00 00 00 00 80 01 28 00 00  .............(..
000000b0: 00 62 2e 74 78 74 50 4b 05 06 00 00 00 00 02 00  .b.txtPK........
000000c0: 02 00 66 00 00 00 50 00 00 00 00 00              ..f...P.....
```

<!-- $ xxd -g1 toy.zip -->
```hexdump 0-34=label 35-39=contents 40-74=label 75-79=contents 80-181=directory 182-203=end
00000000: 50 4b 03 04 14 00 00 00 00 00 00 00 21 00 86 a6  PK..........!...
00000010: 10 36 05 00 00 00 05 00 00 00 05 00 00 00 61 2e  .6............a.
00000020: 74 78 74 68 65 6c 6c 6f 50 4b 03 04 14 00 00 00  txthelloPK......
00000030: 00 00 00 00 21 00 43 11 77 3a 05 00 00 00 05 00  ....!.C.w:......
00000040: 00 00 05 00 00 00 62 2e 74 78 74 77 6f 72 6c 64  ......b.txtworld
00000050: 50 4b 01 02 14 03 14 00 00 00 00 00 00 00 21 00  PK............!.
00000060: 86 a6 10 36 05 00 00 00 05 00 00 00 05 00 00 00  ...6............
00000070: 00 00 00 00 00 00 00 00 80 01 00 00 00 00 61 2e  ..............a.
00000080: 74 78 74 50 4b 01 02 14 03 14 00 00 00 00 00 00  txtPK...........
00000090: 00 21 00 43 11 77 3a 05 00 00 00 05 00 00 00 05  .!.C.w:.........
000000a0: 00 00 00 00 00 00 00 00 00 00 00 80 01 28 00 00  .............(..
000000b0: 00 62 2e 74 78 74 50 4b 05 06 00 00 00 00 02 00  .b.txtPK........
000000c0: 02 00 66 00 00 00 50 00 00 00 00 00              ..f...P.....
```

Every part begins with `PK`, and so does every ZIP. These are the initials of Phil Katz, a programmer in Milwaukee.

> **Story. The initials.** In the 1980s, everyone packed their files with a program called ARC before sending them by modem, as the telephone company counted the minutes. Katz wrote one that did the same and was much faster. The company behind ARC went to court over it. The case was settled in 1988, and Katz needed a format of his own. It was published in 1989, with a plain text file that explains how it works, and anybody could use it for free. Every Word document and every Android app is one of these today.

### Start at the end

A ZIP is read from the back. The last 22 bytes begin with `50 4b 05 06`, that's PK and 5, 6. They say where the list is:

| At | Bytes | Means |
| --- | --- | --- |
| `c0` | `02 00` | the list has 2 entries |
| `c2` | `66 00 00 00` | and is 102 bytes long |
| `c6` | `50 00 00 00` | and starts at 80, hex 50 |

### Then the list

At 80 is the **central directory**. Each entry starts with PK, 1, 2, and has everything one needs: the name, the size packed and unpacked, the method, a checksum, the date, and the place of the file in the archive.

The first entry points to 0, and the second to 40 (`28` at `ae`).

### Then the file

At 0 is the **local header**, PK, 3, 4. It says nearly the same as the entry in the list. After 30 bytes and the name come the contents: `hello`.

The method is 0, which means **stored**: the bytes are there as they were. Method 8 is **deflate**, the usual compression, and it's the subject of the next chapter. For models the difference matters a lot. Stored weights can be used right in the file. Deflated ones have to be unpacked first.

## The same thing twice

You've noticed that a ZIP says everything twice: once in the local header, and once in the directory. It's very practical when the list is torn off. You can walk through the labels from the front, and save what's there. That's what pparse does when a ZIP is cut short.

But two statements can contradict each other. And then it depends on whom you ask.

`twice.zip` has two files called `a.txt`, one behind the other. The list only mentions the second. Python looks at the list:

```console
$ python3 -m zipfile -l twice.zip
File Name                                             Modified             Size
a.txt                                          1980-01-01 00:00:00            8
$ strings twice.zip | grep text
a.txtold textPK
a.txtnew textPK
```

`strings`, which looks for text anywhere in a file, sees that there's more. A program that unpacks from the front, without a look at the list, would find the old text first.

It's not only a curiosity. If the virus scanner reads the labels, and the program that opens the file reads the list, they see two different archives. Attackers have used this again and again. So a good reader compares.

> **Rule.** When a format says something twice, compare. A difference is either damage or intent, and both are worth knowing.

*And since it's read from the end?* What's in front doesn't matter. You can glue a ZIP onto a picture, and it's still both. That's how TensorFlow Lite attaches its label files, and how an installer can be a program and an archive at once.

## tar, a bit at a time

A tar is made of blocks of 512 bytes. For each file, there's a block with the label, and then as many as the contents need, filled up with zeros. Here's the first file, without most of the zeros:

```console
$ xxd -a -g1 -l 1024 toy.tar
00000000: 61 2e 74 78 74 00 00 00 00 00 00 00 00 00 00 00  a.txt...........
00000010: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00  ................
*
00000060: 00 00 00 00 30 30 30 30 36 34 34 00 30 30 30 30  ....0000644.0000
00000070: 30 30 30 00 30 30 30 30 30 30 30 00 30 30 30 30  000.0000000.0000
00000080: 30 30 30 30 30 30 35 00 30 30 30 30 30 30 30 30  0000005.00000000
00000090: 30 30 30 00 30 30 36 37 32 31 00 20 30 00 00 00  000.006721. 0...
000000a0: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00  ................
*
00000100: 00 75 73 74 61 72 00 30 30 00 00 00 00 00 00 00  .ustar.00.......
00000110: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00  ................
*
00000200: 68 65 6c 6c 6f 00 00 00 00 00 00 00 00 00 00 00  hello...........
00000210: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00  ................
*
000003f0: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00  ................
```

The name is at the front. Then come a few numbers, and they're odd: `0000644`, `00000000005`. The numbers are *written as text*, and in **octal**, base eight. The second is the size: 5. A file of 100 bytes would say `00000000144`.

*Why on earth octal text?* tar arrived in Version 7 Unix in 1979. Computers then differed a lot in how they stored a number: the order of the bytes, and even how many bits there were to a byte. Text was the one thing they could all agree on. And octal was simply what one used at the time.

At 257 is `ustar`. That was added about ten years later, when the format became a standard. The older ones have nothing there, and a reader must tell them by the checksum of the label.

At the end are two blocks of zeros. There's no list. If you want to know what's in a tar of 100 GB, you have to hop from label to label. You don't need to read the contents, though: the size tells you where the next one is.

> **Aside.** You can append to a tar, just as you could append to a tape. The new file is written after the others, and if one of the same name was there already, the later one counts. The old one is still in the archive.

## The maps

<figure>

![A ZIP archive: files with local headers, then the directory and the end record](../../diagrams/pparse/formats/zip.svg)

<figcaption>ZIP: read from right to left.</figcaption>
</figure>

<figure>

![A tar archive: blocks of 512 bytes with a header for each file](../../diagrams/pparse/formats/tar.svg)

<figcaption>tar: read from left to right.</figcaption>
</figure>

| | ZIP | tar |
| --- | --- | --- |
| Finding one file | from the list | hop through the labels |
| Without the end | labels still there | nothing lost but the rest |
| Reading while it arrives | with trouble | easily |
| Compression | each file on its own | none: the whole tar is compressed afterwards |

The last line explains why you see `.tar.gz` everywhere and never `.zip.gz`. A compressed tar is smaller, since similar files help each other. In exchange, you can't get at the last file without unpacking everything before it.

## Large files

ZIP was made with four bytes for each size and position, and that's enough for 4 GB. Models are often larger. For these there's **ZIP64**: the old field says `FF FF FF FF`, for "look elsewhere", and the real number is in an extra field of eight bytes. It's a patch, and it's been a good one. But old programs don't know it.

tar has the same trouble with names of more than 100 characters, and with files over 8 GB. It has two patches, one from GNU and one from the standard, called *pax*. Both put an additional file in front of the real one, which only says: "the next one's real name is …".

## What pparse makes of it

```console
$ pparse parse toy.zip | cut -c1-100
node @1:0+204 = 40003([["entries", 2]])
  entry = 40003([["name", "a.txt"], ["method", 0], ["flags", 0], ["crc32", 907060870], ["compressed_
    data @1:35+5
  entry = 40003([["name", "b.txt"], ["method", 0], ["flags", 0], ["crc32", 980881731], ["compressed_
    data @1:75+5
$ pparse parse toy.tar | cut -c1-100
node @1:0+10240 = 40003([["entries", 2]])
  entry @1:512+5 = 40003([["name", "a.txt"], ["size", 5], ["mode", 420], ["uid", 0], ["gid", 0], ["m
  entry @1:1536+5 = 40003([["name", "b.txt"], ["size", 5], ["mode", 420], ["uid", 0], ["gid", 0], ["
```

Each member has a position, so everything that you know about nested files works: what's inside gets recognized in its turn. A stored member is a piece of the same source, `@1`. A deflated one becomes a source of its own:

```console
$ pparse parse deflated.zip | tail -1
    data @2:0+15
```

## Summary

You find one file among many with a list, or by hopping from label to label. ZIP has a list at the end, and labels too. tar has only labels, and can be read as it comes. When a ZIP's labels and its list disagree, two programs can see two different archives.

We've said "compressed" a few times now, and it's time to say how that works.

## Try it

1. Put any text in front of `toy.zip` with `cat`, and list the result with `python3 -m zipfile -l`. *(It still works.)*
2. How long is a tar with a single empty file, before it's filled up? *(One label and two blocks of zeros: 1,536 bytes. Most programs then fill it up to 10,240, the length of a record on tape.)*

## Reference

| ZIP | Signature | Fixed length | Then |
| --- | --- | ---: | --- |
| Local header | `PK 03 04` | 30 | name, extra, contents |
| Data descriptor | `PK 07 08` (optional) | 16 | sizes, if they weren't known in time |
| Directory entry | `PK 01 02` | 46 | name, extra, comment |
| ZIP64 end, and its locator | `PK 06 06`, `PK 06 07` | 56, 20 | |
| End record | `PK 05 06` | 22 | comment |

| tar | At | Length |
| --- | ---: | ---: |
| name | 0 | 100 |
| mode, owner, group | 100 | 8 each |
| size, in octal | 124 | 12 |
| time, in octal | 136 | 12 |
| checksum | 148 | 8 |
| kind: `0` file, `5` folder, `L` GNU long name, `x` pax | 156 | 1 |
| `ustar` | 257 | 6 |

ZIP follows PKWARE's APPNOTE.TXT, and tar follows POSIX. Both were read in December 2026.
