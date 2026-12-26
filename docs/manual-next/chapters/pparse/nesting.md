# Files inside files

The largest set of Russian nesting dolls on record has 51 of them. The outermost is 54 cm tall. The last is about 3 mm, which is
roughly a sesame seed with a face.

The files that models travel in don't go quite so deep, but the principle is familiar. A `.tar.gz` is a tar inside a gzip. A PyTorch model is a ZIP with a pickle inside. A Keras model is a
ZIP with an HDF5 file in it, and that is practically a file system of its own. The doll you're looking for is always the smallest.

> **The question.** How do you get to a tensor that's four layers down? And how does a program keep track of where bytes came
> from, when half of them exist in no file at all?

## Open all of them

`delivery.tar.gz` was made for this chapter: a tiny model, zipped, put in a tar, and compressed. One command opens the whole set:

```console
$ pparse parse delivery.tar.gz | grep -E '^ *(stream|entry|data|tensor)' | cut -c1-79
  stream @1:0+267 = 40003([["index", 0], ["flags", 0], ["mtime", 0], ["xfl", 2]
    data @2:0+10240
        entry @2:512+201 = 40003([["name", "release.zip"], ["size", 201], ["mod
            entry = 40003([["name", "model.safetensors"], ["method", 8], ["flag
              data @3:0+80
                  tensor @3:72+8 = 40003([["name", "bias"], ["dtype", "F32"], [
```

Read it by its indentation. A `stream` from the gzip, then an `entry` of the tar called `release.zip`. In that is an `entry` of the ZIP called `model.safetensors`, and in that is
a `tensor` called `bias`. Nobody had to unpack anything, and there's no folder of leftovers to clean up.

## Three jobs

It looks like one act of unwrapping repeated, but really there are three different ones here, and pparse keeps
them apart.

A **codec** turns bytes into other bytes. gzip is one. It doesn't know or care what's inside.

A **container** lists what's in it and hands over one item at a time, as tar and ZIP do. If the item isn't compressed, no work is needed: it's just a stretch
of the bytes you already have.

A **parser** works out what bytes *mean*, and gives you nodes: this is a tensor, and here's its shape.

<figure>

![Parser, codec and container, and a tar.gz going through all three](../../diagrams/pparse/04-parser-codec-container.svg)

<figcaption>The three jobs. A real file is a chain of them, and any order is possible.</figcaption>
</figure>

One format can have two of the jobs. ZIP is a container and also has a structure worth parsing. But as long as the *jobs* are separate, they combine freely. The Safetensors parser knows nothing about gzip,
and it doesn't have to. It's handed some bytes and reads them.

That's how a few dozen plugins can handle combinations nobody planned for. A format that is new to pparse
works inside every archive on the day it's added.

## Which bytes are these?

Look again at the numbers after the `@`, this time all of them:

```console
$ pparse parse delivery.tar.gz | grep -o -E '^ *(stream|data|tensor) @[0-9]+:[0-9]+\+[0-9]+'
  stream @1:0+267
    data @2:0+10240
              data @3:0+80
                  tensor @3:72+8
```

`@1` is the file on the disk. `@2` is something new: the 10,240 bytes that come *out* of the gzip. They were never in any file. And `@3` is what came out of the ZIP entry.

Each of these is a **source**, a row of bytes with a number. Some sources are files. Others are **derived**, which means that they were computed from
another, and pparse remembers the recipe: *source 2 is source 1, put through gzip*. So the bytes don't have to be kept. If they're needed again,
they can be made again.

*And if you only want something from the middle?* For an uncompressed item, that's easy arithmetic. In a compressed stream you can't jump in, because each piece refers to what came
before it. So a codec leaves itself bookmarks as it goes. When you ask for a piece near the end, it goes on from the
nearest one instead of starting over.

<figure>

![Reading three megabytes from the middle of a compressed file, with and without bookmarks](../../diagrams/pparse/05-checkpoints.svg)

<figcaption>With a bookmark every so often, reading from the middle costs a short run-up and not the whole way from the start.</figcaption>
</figure>

## When to stop opening

There's a trap in "open everything". A file called `42.zip` has been going around the internet for decades, and nobody knows who made it. It's 42 KB. Inside are 16 ZIP files, each of which holds 16 more, five levels
down. Unpacked completely, it comes to about 4.5 petabytes. A program that dutifully opens everything won't come back from it soon.

Worse, some compressed files decompress to *themselves*. The programmer Russ Cox published a few in 2010. Those have no innermost doll at all.

So the host counts. At most 16 sources may be made from one another. No honest file comes close to that, and anything deeper is noted and left shut. This one has the word "hello" in it, compressed 20 times over:

```console
$ pparse parse deep.gz | grep -c '^ *data @'
16
$ pparse parse deep.gz | grep '!'
                                                                                                  ! limit: the data is not decoded: archives nest too deep
```

The limit stops the endless kind. Against the merely enormous kind, the better protection is not to ask for everything. `pparse get` with a path opens one doll at each level and leaves the rest alone.

> **Aside.** You may wonder how the innermost bytes can be found without opening everything on the way. They can't. But only the things *on the way* have to
> be opened. In an archive of a thousand models, the other 999 stay shut.

## Summary

A model often sits several layers deep. Codecs turn bytes into bytes, containers hand over items, and parsers find
meaning; a real file is a chain of those. Bytes that come out of a codec are a source of their own, with a note of how they were made, so any of them can be made again.

All of the layers are now open, and there's a tensor called `bias` at the bottom. How do you tell somebody else where it is? "In the file that's in the zip that's in the
tar" is a start.

## Try it

1. Unpack `delivery.tar.gz` by hand until you reach the model. How many commands did it take, and how many files are lying around now?
2. Why can't the tensor's position be given as an offset in `delivery.tar.gz`? *(Its bytes aren't in there. What's there are compressed bytes from which it can be computed.)*
