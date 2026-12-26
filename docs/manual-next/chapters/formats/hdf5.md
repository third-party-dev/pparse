# HDF5

In the early 1990s, NASA was planning a fleet of satellites to watch the Earth. They would send down more data than anyone had ever had to keep, year after year, from instruments of every kind. And somebody would have to be able to read it in thirty years.

So a group looked at the file formats that were available. They went through fifteen, and settled on one from the supercomputing center in Illinois. Its makers had begun it in 1987, under the name of AEHOO, for "All Encompassing Hierarchical Object Oriented format". By then it had a name that people could say: HDF.

Its fifth version, from 1998, is a different format altogether, and it's the one everybody uses. Weather data is stored in it, and the signals of colliding black holes. And since a library named Keras chose it in 2015, so are a great many neural networks.

> **The question.** What if one file could hold what a whole hard disk holds: folders, files, notes on each, and arrays too large for memory?

## A warehouse in a file

HDF5 isn't a layout as much as a storage service. Think of a warehouse. You don't walk along the shelves and look for your boxes. You go to the desk, the clerk looks in a card index, and the card says: hall 2, row 14. When something new comes in, it's put wherever there's room, and there's a new card.

The advantage is that anything can be added or taken out at any time. The drawback is that a map of the hall tells you nothing. You have to go by the cards.

There are only three things to know:

- A **group** is a folder. It holds groups and datasets, with names.
- A **dataset** is an array with a type and a shape.
- An **attribute** is a note attached to either.

## A small file, by hand

`compact.h5` has a single dataset, called `c`, with the numbers 0, 1, 2 and 3. That's 16 bytes of contents, and the file has 1,416.

```console
$ xxd -a -g1 -l 0xa0 compact.h5
00000000: 89 48 44 46 0d 0a 1a 0a 00 00 00 00 00 08 08 00  .HDF............
00000010: 04 00 10 00 00 00 00 00 00 00 00 00 00 00 00 00  ................
00000020: ff ff ff ff ff ff ff ff 88 05 00 00 00 00 00 00  ................
00000030: ff ff ff ff ff ff ff ff 00 00 00 00 00 00 00 00  ................
00000040: 60 00 00 00 00 00 00 00 01 00 00 00 00 00 00 00  `...............
00000050: 88 00 00 00 00 00 00 00 a8 02 00 00 00 00 00 00  ................
00000060: 01 00 01 00 01 00 00 00 18 00 00 00 00 00 00 00  ................
00000070: 11 00 10 00 00 00 00 00 88 00 00 00 00 00 00 00  ................
00000080: a8 02 00 00 00 00 00 00 54 52 45 45 00 00 01 00  ........TREE....
00000090: ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff  ................
```

At the front is a signature, `\x89HDF\r\n\x1a\n`. It looks careless, and is anything but. The first byte isn't text, so nobody takes the file for one. If a program "repairs" the line breaks, the signature is broken, and one notices. PNG pictures use the same trick.

Then comes the **superblock**. It says how long the addresses are (8 bytes), how long the whole file is (`88 05`, 1,416), and where the root group is. That's at `40`: address `60`.

### To the desk

From here, you go by the cards:

| Go to | You find | And it says |
| --- | --- | --- |
| `60` | the root group | my names are in the index at `88`, and in the text store at `2a8` |
| `88` | `TREE`, the index | one entry: see `440` |
| `440` | `SNOD`, a drawer of the index | one name: it's in the text store at place 8, and the object is at `320` |
| `2a8` | `HEAP`, the text store | the texts begin at `2c8` |
| `2d0` | the letter `c` | that's the name |
| `320` | the dataset | and here we are |

Six stops, to find out that there's a dataset called `c`. With one dataset that's absurd. With ten thousand it's the reason why you can find one quickly.

### The dataset

```console
$ xxd -g1 -s 0x320 -l 0x80 compact.h5
00000320: 01 00 06 00 01 00 00 00 10 01 00 00 00 00 00 00  ................
00000330: 01 00 18 00 00 00 00 00 01 01 01 00 00 00 00 00  ................
00000340: 04 00 00 00 00 00 00 00 04 00 00 00 00 00 00 00  ................
00000350: 03 00 10 00 01 00 00 00 10 08 00 00 04 00 00 00  ................
00000360: 00 00 20 00 00 00 00 00 05 00 08 00 01 00 00 00  .. .............
00000370: 02 01 02 01 00 00 00 00 08 00 18 00 00 00 00 00  ................
00000380: 03 00 10 00 00 00 00 00 01 00 00 00 02 00 00 00  ................
00000390: 03 00 00 00 00 00 00 00 12 00 08 00 00 00 00 00  ................
```

It's a list of **messages**. Each has a kind and a length. Four of them tell us what we want:

| At | Kind | Says |
| --- | --- | --- |
| `330` | 1, dataspace | one dimension, 4 elements |
| `350` | 3, datatype | whole number, with sign, 4 bytes |
| `368` | 5, fill value | what to show for places that nobody has written |
| `378` | 8, layout | *compact*: the data is right here |

And there are the numbers, at `384`: 0, 1, 2, 3.

pparse has gone the same way:

```console
$ pparse parse compact.h5 | tail -1 | cut -c1-150
  tensor @1:900+16 = 40003([["name", "c"], ["address", 800], ["dtype", "I32"], ["itemsize", 4], ["shape", [4]], ["nbytes", 16], ["layout", "compact"],
$ pparse get 'compact.h5#ns+hdf5:/c' --bytes | xxd -g4 -e
00000000: 00000000 00000001 00000002 00000003  ................
```

## Three ways to store an array

"The data is right here" only works for tiny things. There are three layouts:

- **Compact:** in the dataset's own header.
- **Contiguous:** in one piece, somewhere else. The header has the address.
- **Chunked:** cut into blocks of equal shape, each somewhere else, with one more index to find them.

Chunks are the clever one. Think of a table with a million rows and a thousand columns, stored row after row. If you want one column, you have to visit every row. Cut it into tiles, and you only fetch the tiles that the column runs through. A table can also grow, by adding tiles.

And each chunk can be compressed on its own. You remember what that's good for: you can get at the middle without unpacking the beginning. HDF5 calls these steps **filters**. One of them is `shuffle`, and it does precisely what we did by hand with BERT's weights: all first bytes together, all second bytes, and so on, so that the predictable ones are in one place. (`fletcher32` is a checksum.)

```console
$ pparse parse earliest.h5 | grep -m1 '"gz"' | grep -o '"shape.*fletcher32"'
"shape", [4000]], ["nbytes", 16000], ["layout", "chunked"], ["chunk_shape", [1000]], ["filters", ["shuffle", "deflate", "fletcher32"
```

## The map

<figure>

![An HDF5 file: superblock, groups, indexes, headers and data in any order](../../diagrams/pparse/formats/hdf5.svg)

<figcaption>HDF5: only the superblock has a fixed place. The rest is wherever there was room.</figcaption>
</figure>

## What goes wrong

**The file is mostly air.** In small files, the indexes are far larger than the contents. Count the zeros in ours:

```console
$ python3 -c "d = open('compact.h5', 'rb').read(); print(d.count(0), 'of', len(d))"
1287 of 1416
```

**Deleted isn't gone.** When you delete a dataset, its card is thrown away. The numbers stay where they were until something else needs the room, and the file doesn't get smaller. Whoever looks at the raw bytes can still find them.

**A name can lead out of the file.** HDF5 has links. A soft link is a path, like a shortcut on your desktop. An *external* link names a dataset in *another file*. For a program that opens files from strangers, that's worth a thought. pparse shows the link and doesn't follow it.

**It may not begin at the beginning.** Somebody can put 512 bytes of anything in front, or 1,024, or 2,048, and so on. That's the *user block*. The signature is then found at 512, and all addresses count from there.

> **Rule.** In a format that manages its own space, look at what's *not* listed: gaps, leftovers, blocks at the front. Nobody has claimed that they're empty.

## Two formats under one name

HDF5 has grown for more than twenty-five years. The version you've just walked through is the oldest, with `TREE` and `SNOD`. Newer files have other indexes, called `BTHD`, `FRHP` and `OHDR`, and checksums. Both are still being written, since the library writes the oldest form it can unless you tell it otherwise. That's good for old readers, and it doubles the work for everyone who writes a new one.

## Summary

HDF5 puts a file system into a file. Groups are folders, datasets are arrays, attributes are notes. You find everything by addresses that start in the superblock. Large arrays are cut into chunks, which can be read and compressed one by one. In return the file has no order you could see from outside, and it may hold things that nobody lists.

It doesn't say what a *model* looks like, though. For that you need an agreement, and that's the next chapter.

## Try it

1. A file has the signature at offset 512, and an object at address 96. Where is it in the file? *(At 608.)*
2. A dataset has 10 × 100 numbers in chunks of 4 × 50. How many chunks are there? *(3 × 2 = 6. The ones at the lower edge are only partly used, but they're stored at full size.)*

## Reference

| Marker | Is |
| --- | --- |
| `89 48 44 46 0d 0a 1a 0a` | the signature, at 0, 512, 1024, 2048, … |
| `TREE`, `SNOD`, `HEAP` | older index, its entries, its names |
| `OHDR`, `OCHK` | newer object header, and its continuation |
| `BTHD`, `BTLF`, `BTIN` | newer index |
| `FRHP`, `FHDB`, `FHIB` | newer store for names and attributes |
| `GCOL` | store for texts of any length |

| Message | Kind |
| --- | ---: |
| dataspace (shape) | 1 |
| datatype | 3 |
| fill value | 5 |
| link | 6 |
| data layout | 8 |
| filters | 11 (hex `0b`) |
| attribute | 12 (hex `0c`) |
| where a group keeps its names | 17 (hex `11`) |

This follows the HDF5 File Format Specification, read in December 2026.
