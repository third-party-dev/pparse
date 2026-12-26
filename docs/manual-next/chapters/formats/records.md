# Stores and records

This chapter has two formats that you won't find by looking for a model. One is *underneath* it: a small database that keeps the pieces of a checkpoint. The other is what went *into* it: the training data, one example after the other.

They're very different. One is made so that you can find anything at any time, even what you had last week. The other is made to be read once, from front to back, as fast as the disk can go.

> **The question.** What does a format look like when it's been built for one single way of using it?

## OCDBT, or a checkpoint that remembers

Checkpoints from JAX consist of very many small things, and files are bad at that. So Google's TensorStore has a store that puts them into a few large files. Its name is a mouthful: **Optionally-Cooperative Distributed B+ Tree**, or OCDBT. The last three words are the ones that matter.

```console
$ find -L orbax -type f
orbax/d/0
orbax/d/1
orbax/manifest.ocdbt
```

### Finding something

Imagine a large library. At the entrance there's a sign: *A to K upstairs, L to Z downstairs.* Upstairs there's another: *A to D on the left.* And at the shelf there's one for each board. Three signs, and you stand in front of your book, whether there are a thousand in the house or ten million.

That's a **B+ tree**. A *node* is a sign: a sorted list of names with where to go next. At the bottom, the *leaves* have the values themselves, or say in which file they are.

`manifest.ocdbt` is the sign at the entrance:

```console
$ pparse parse orbax/manifest.ocdbt | sed 's/\], \[/],\n    [/g' | sed -n '9,20p'
    ["prefix", 0],
    ["height", 1],
    ["keys", 6],
    ["tree_bytes", 268],
    ["value_bytes", 563],
    ["generation", 1],
    ["commit_time", 1700000000000000001],
    ["file", "d/0"],
    ["base", 0],
    ["offset", 186],
    ["length", 82]])
```

So the root of the tree is in the file `d/0`, at byte 186, and has 82 bytes. There are 6 keys.

### Remembering

Now for the clever part. When a value changes, nothing is overwritten. The new value is appended somewhere, and so is a new leaf that points to it. The leaf is part of a tree, so there's a new branch above it, and a new root. The unchanged parts are used by both trees.

At the end, the manifest gets one line more: *version 7 has its root over there*. The old line stays. So the old state is still there, whole and readable:

```console
$ pparse parse ocdbt/manifest.ocdbt | grep tree | sed 's/\["prefix.*"height"/... ["height"/; s/\["tree_bytes.*"generation"/... ["generation"/' | cut -c1-140
  tree = 40003([["name", ""], ... ["height", 0], ["keys", 0], ... ["generation", 1], ["commit_time", 1700000000000000001]])
  tree = 40003([["name", ""], ... ["height", 1], ["keys", 38], ... ["generation", 4], ["commit_time", 1700000000000000004], ["file", "proces
  tree = 40003([["name", ""], ... ["height", 2], ["keys", 38], ... ["generation", 7], ["commit_time", 1700000000000000007], ["file", "d/seco
```

Three versions, in one store: an empty one, then 38 keys, then 38 keys again, with some changes. It's how accountants work. You never erase an entry. You write a correction below it.

Everyone can read while someone's writing, since nothing they see is being changed. And a crash in the middle does no harm. As long as the manifest hasn't got the new line, the new version doesn't exist.

If you examine such a checkpoint, remember the old lines. What somebody has "deleted" may only be missing from the newest version.

<figure>

![OCDBT: a manifest with versions, and data files with values and tree nodes](../../diagrams/pparse/formats/tensorstore-ocdbt.svg)

<figcaption>OCDBT: the manifest has the versions. The files in d/ have values and signs mixed together.</figcaption>
</figure>

The keys look like paths: `params.kernel/.zarray`, `params.kernel/0.0`. These are the names from the last chapter, in the spelling of version 2. So this is the box that the tiles are in.

## TFRecord, or one after the other

To train on ten million pictures, you could store ten million files. Then the disk spends its time on opening and closing. It's much quicker to put them all in a row and let the disk run.

**TFRecord** is that row, and there's hardly anything to it. This file has two records, `hello` and `goodbye`:

```console
$ xxd -g1 toy.tfrecord
00000000: 05 00 00 00 00 00 00 00 ea b2 04 3e 68 65 6c 6c  ...........>hell
00000010: 6f bb 1f 1c 19 07 00 00 00 00 00 00 00 bb d7 9f  o...............
00000020: 11 67 6f 6f 64 62 79 65 86 77 e8 8f              .goodbye.w..
```

<!-- $ xxd -g1 toy.tfrecord -->
```hexdump 0-7=length 8-11=check 12-16=contents 17-20=check 21-28=length 29-32=check 33-39=contents 40-43=check
00000000: 05 00 00 00 00 00 00 00 ea b2 04 3e 68 65 6c 6c  ...........>hell
00000010: 6f bb 1f 1c 19 07 00 00 00 00 00 00 00 bb d7 9f  o...............
00000020: 11 67 6f 6f 64 62 79 65 86 77 e8 8f              .goodbye.w..
```

There's a length, a checksum, the contents and another checksum. Then comes the next one. There's no signature, no header, no count and no end mark.

*Why a checksum for the length alone?* Because everything hangs on it. If one bit in a picture flips, you have a bad picture. If one bit in a length flips, you jump to a wrong place, take whatever's there for the next length, and lose everything that follows. So you check the length *before* you jump.

It's also how you recognize the format. There's no signature, but you can compute the checksum of the first eight bytes, and compare it with the next four. It would be a strange coincidence if they agreed.

<figure>

![TFRecord: records with a length, a check of the length, the payload and its check](../../diagrams/pparse/formats/tfrecord.svg)

<figcaption>TFRecord: sixteen bytes of wrapping for each record.</figcaption>
</figure>

> **Aside.** The checksums are *masked*: turned by some bits, with a constant added. The people who made it had noticed that a checksum over data which contains its own checksum has awkward properties. If you compute a plain CRC-32C and it doesn't match, you haven't made a mistake. You've forgotten the mask.

What's in a record isn't fixed. Mostly it's a protobuf message, `tf.train.Example`, with names and lists of values. You'll also meet the same row in files called `events.out.tfevents…`. These are the diaries of a training, which TensorBoard makes its curves from. They have the date, the name of the computer, and how the loss went down, and people forget them in the folder of their model.

## Two opposites

| | OCDBT | TFRecord |
| --- | --- | --- |
| Made for | finding one thing | reading everything |
| Index | a tree | none |
| Changes | new version beside the old | only by appending |
| If a byte breaks | that node or value is lost | that record is lost, or, for a length, the rest |
| Typical contents | pieces of arrays | examples for training |

> **Rule.** Ask what a format is *for* before you ask what's in it. Its layout is the answer to the first question.

## Summary

OCDBT is made to be looked up, so it has a tree of signs, and it keeps old versions since it never overwrites. TFRecord is made to be read through, so it's a row with nothing in between but lengths and checks. You recognize both by numbers: the first by its signature, the second by a checksum that comes out right.

We've now seen several formats use JSON for the part that people should be able to read. It's high time that we looked at JSON itself.

## Try it

1. In a TFRecord the first record is 1,000 bytes long. Where does the second one start? *(At 1,016.)*
2. In `toy.tfrecord`, change a letter of `hello`. Which of the four checksums is now wrong? *(The second.)*

## Reference

| OCDBT | Bytes |
| --- | --- |
| Manifest | `0C DB 3A 2A` |
| Tree node (B+ tree) | `0C DB 20 DE` |
| Node of the version tree | `0C DB 12 34` |
| After it | length (8), version and compression (varints; 0 plain, 1 Zstandard), contents, CRC-32C |

| TFRecord | Length |
| --- | ---: |
| length of the contents | 8 |
| masked CRC-32C of these 8 bytes | 4 |
| contents | as given |
| masked CRC-32C of the contents | 4 |

The mask: turn right by 15 bits, then add hex `a282ead8`. This follows the documentation of TensorStore and TensorFlow, read in December 2026.
