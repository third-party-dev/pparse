# Files that are too big or broken

Every holiday cottage has a jigsaw puzzle, and there are always pieces missing. Nobody packs it away
for that reason. You put together what's there. By the end you know it's a harbor with two boats, and exactly where the three holes
are.

Software is rarely so relaxed. Give most programs a file with a piece missing and they'll report an error and hand
you nothing, not even the 90% that was fine. This isn't laziness. A program that wants to *use* a model
has no use for most of one. But if you want to *know* something about the file, the harbor is still there.

> **The question.** How can a file be read that doesn't fit in memory, or that stops in the middle? And why do those
> turn out to be the same problem?

## Two hundred gigabytes

Start with the big one. This file claims to be 200 GB long:

```console
$ stat -c '%s bytes' huge.safetensors
200000000088 bytes
$ pparse parse huge.safetensors --stats 2>&1 | grep -o 'bytes_read=[0-9]*'
bytes_read=65536
$ pparse parse huge.safetensors | tail -1 | cut -c1-90
  tensor @1:88+200000000000 = 40003([["name", "large"], ["dtype", "U8"], ["shape", [200000
```

It took a few milliseconds and 64 KB. (It's a toy, though an honest one. The file really has that length, but its contents are
one long stretch of zeros that the disk doesn't bother to store.)

You already know half of the reason from the first session. pparse writes down where the tensor is and doesn't
fetch it. In the picture, that's the gray boxes: a placeholder with an offset and a length, a few dozen bytes to stand for 60 GB.

<figure>

![A 200 GB file on disk, with small placeholders for its tensors in memory](../../diagrams/pparse/08-bigger-than-memory.svg)

<figcaption>The map stays in memory and the land stays on the disk. Only the rows somebody asks for are read.</figcaption>
</figure>

The other half is a matter of discipline. It's easy to be careful when everything's in the header. But some formats put a list of a
hundred thousand names in the way, and some put the description at the very end. So the parser never gets to
hold the whole file, not even for a moment, in any format. It asks for a piece, says what it found in it, and asks for the next.

## The file that stops

Now the broken one. `backup.tar.gz` was an archive with three small models. The copy stopped after two thirds. The usual tool has this to say:

```console
$ tar tzf backup-cut.tar.gz 2>&1 | grep -v '^gzip\|^$'
first.safetensors
second.safetensors
tar: Unexpected EOF in archive
tar: Error is not recoverable: exiting now
```

That's fairly good, in fact: it managed two names before it gave up. Here's pparse:

```console
$ pparse parse backup-cut.tar.gz | cut -c1-88 | grep -v -E '^ *(member|object|string|int|array)'
node @1:0+7638 = 40003([["members", 1]]) [failed]
  ! truncated: the file ends inside the deflate stream
  stream @1:0+7638 = 40003([["index", 0], ["flags", 0], ["mtime", 0], ["xfl", 2], ["os",
    ! truncated: the file ends inside the deflate stream
    data @2:0+9161
      ! truncated: the file ends inside the deflate stream
      node @2:0+9161 = 40003([["entries", 2]]) [failed]
        ! truncated: the archive ends inside a member's data
        entry @2:512+4072 = 40003([["name", "first.safetensors"], ["size", 4072], ["mode
          node @2:512+4072 = 40003([["header_length", 64], ["data_offset", 72], ["tensor
            tensor @2:584+4000 = 40003([["name", "first"], ["dtype", "F32"], ["shape", [
        entry @2:5120+4041 = 40003([["name", "second.safetensors"], ["size", 4080], ["mo
          ! truncated: the archive ends inside this member's data
```

Read it from the top. The compressed file ends too early. What could be decompressed is 9,161 bytes of an archive, and that ends too early as well.
It has a first model, complete, with its tensor. It has a second one, of which 4,041 bytes out of 4,080 are there. Of the third there's no trace, and
nothing claims otherwise.

Each `!` is on the exact node that has the problem. Nothing above or beside it was thrown away. That's the jigsaw, with the holes marked.

The second model was nearly complete, so let's not give up on it either. Its tensor should have 4,000 bytes:

```console
$ pparse get 'backup-cut.tar.gz#dat+gzip:/#ns+tar:/second.safetensors#ns+safetensors:/second' --bytes | wc -c
pparse: only 3961 of 4000 bytes are there: the input ends before the deflate stream does
3961
```

You get what's there *and* the complaint. 3,961 bytes are 990 good numbers out of 1,000. Whether that's of any use is up to you, which is where such a decision belongs.

<figure>

![A cut gzip file, the cut tar in it, and what can be recovered at each level](../../diagrams/pparse/07-truncated-nested.svg)

<figcaption>The same idea with a photo archive. One cut runs through every layer, and at each one everything to the left of it is good.</figcaption>
</figure>

> **Story. The unsinkable tape.** The `tar` in `backup.tar.gz` stands for *tape archive*. It dates from the 1970s, when a backup was a reel of magnetic tape
> and tapes went bad in the middle. The format has no table of contents. In front of each file stands a small label with its name and size, and that's all.
> It looks primitive today. It's also the reason why a cut tar can be read up to the cut, while a ZIP file, which keeps its table of contents
> at the end, loses that first.

## Small steps

*How does a parser avoid getting confused in the middle of something?* By never being in the middle of something.

Imagine reading a long form aloud to somebody who writes down the answers. If the phone cuts out after "date of birth", you've lost
one answer, not the conversation, provided that they write down each answer as it comes.

A pparse parser works in **steps**. In a step it gets some bytes, and hands back what it learned plus a note about where it is. That's then written down, all
of it or none. If there aren't enough bytes for a step, the parser says *not yet*, and nothing has changed.

<figure>

![A step runs out of data, waits, and runs again when more has arrived](../../diagrams/pparse/06-resumable.svg)

<figcaption>Running out of data isn't an error in the middle of a step. It's an answer: not yet.</figcaption>
</figure>

Here's a piece of JSON that ends in the middle of the word `true`:

```console
$ cat cut.json; echo
{"name": "tiny", "layers": [1, 2, 3], "done": tr
$ pparse parse cut.json
node @1:0+48 [failed]
  ! truncated: the node ends inside a value
  object @1:0+48 [failed]
    member @1:1+14 = "name"
      string @1:9+6 = "tiny"
    member @1:17+19 = "layers"
      array @1:27+9
        int @1:28+1 = 1
        int @1:31+1 = 2
        int @1:34+1 = 3
    member @1:38+10 = "done" [failed]
```

The name is there and so are the three layers. `done` was started and is marked as failed, and there is no guess about what it might have been.

Now you can see why big and broken are one problem. A file that's too big is one where you only have some of the bytes *now*. A broken one is where
you only have some of the bytes *ever*. For a parser that works piece by piece and writes down each result, there's hardly a difference. It never needed the
rest to be sure of what it already has.

> **Rule.** What was read before the damage is as good as if there were no damage. Keep it, and mark precisely where it ends.

## What it can't save

There are limits. In a compressed stream each part is described in terms of what came before, so damage in the *middle* usually costs everything from there on. The formats
that keep their description at the end lose it first when they're cut. pparse can sometimes go around that, because a ZIP repeats most of its table in front of each
entry. A file that was scrambled instead of cut may look perfectly healthy, with wrong numbers in it. Only a checksum would notice, and many model formats don't have one.

And one more thing. "Truncated" describes a file. It doesn't say why. A failed download, a full disk and a deliberately damaged file all look the same from
here.

## Summary

pparse can read a file larger than memory because it notes where things are and fetches them only when asked. It can read a broken file because it works in
small steps, and each finished step is kept. Both come from the same habit: never needing the whole file. What's missing is marked on the
exact node it belongs to.

One thing went by quickly. That broken archive was a gzip stream with a tar in it, with a model in *that*, and pparse opened them all without being told to. That deserves a closer look.

## Try it

1. Cut `backup.tar.gz` yourself, with `head -c 3000 backup.tar.gz > short.tar.gz`. What's the first thing you lose?
2. A Safetensors file is missing its last 100 bytes. What can you still say about it? And if it's missing the *first* 100? *(Everything except the end of the last tensor. In the second case almost nothing: the description was there.)*
