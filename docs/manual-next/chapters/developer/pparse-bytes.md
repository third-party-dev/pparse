# Fetching and decoding

<!-- files from: ../pparse/big-or-broken -->

This chapter is about how bytes get to a parser: how small reads are joined and kept, and how packed data is decoded only as far as it's needed.

> **The question.** A parser asks for tiny pieces of a file, often thousands of them, and sometimes of a file that's packed. How can that be quick, and how can it stay within a fixed amount of memory?

## Small questions, large answers

A parser asks for what it needs to know: eight bytes here, forty there. If each of these went to the disk, most of the time would go into asking. The operating system has to be called every time, and what it does to deliver eight bytes is nearly the same as for sixty-five thousand.

Grace Hopper used to hand out pieces of wire at lectures, each 11.8 inches long, about as far as electricity can get in a billionth of a second. We write "read eight bytes" in one place and "add two numbers" in the next, and they look alike on the screen. In length of wire, they are a continent and a room.

The remedy is as old as disks. Read more than you were asked for, and keep it, because the next question is probably about something close by. pparse tries three places, one after the other:

<figure>

![A request looks in the data read ahead for the step, then in eight blocks of 64 KiB, then in the file](../../diagrams/pparse-reading.svg)

<figcaption>The path of a request for bytes, and how neighboring ranges are joined.</figcaption>
</figure>

**Read ahead.** A step can ask for a hundred places at once, and the host sees all of them before it reads any. It sorts them, joins those with less than 4,096 bytes in between, and fetches each group in one go.

**Recent blocks.** Small reads fetch a block of 64 KiB, and the last eight blocks are kept. Eight isn't many. It's enough because parsers rarely jump between more than a few places at a time, and with so few there's no search worth mentioning.

**The file.** What isn't in either place is read directly. Large reads always are, since keeping them would push everything else out.

You can see the effect in numbers. This file claims 200 billion bytes, and nearly all of it is one tensor. Next to it are some real ones:

```console
$ python3 reads.py huge.safetensors bert.safetensors bert.onnx yolo11n.pt
     in the file         read
 200,000,000,088      102,926  huge.safetensors
         520,212      102,926  bert.safetensors
         449,599      391,820  bert.onnx
       5,613,764    1,870,876  yolo11n.pt
```

Look at the first line: 200 GB, and about 100 KB were enough to list everything in it. That is one block for the parser, and before it a look at the first 37,390 bytes to find out what the file is. That look is so long because a disc has its mark behind the first 32 KiB.

Then look at the third. pparse read most of the file, though nobody asked for a single weight. An ONNX file is a chain of messages that say how long they are, and there's no list of them at the front. The parser asks for a stretch at the place where it is, finds out that the next message is a large one, jumps over it, and goes on from there. In a file as small as this, most weights are so short that they lie in the same block as the message after them, so they're read along. For a file of ten gigabytes, what counts are the large ones, and those are skipped.

## How long is it, really?

The most dangerous number in this part of the code is the length in a request. It often comes straight from the file, and a file can say anything. The toy parser at the start of this part died from exactly that.

So the sources never trust it. Before anything is allocated or read, a request is cut down to what the file has. The function is called `clipped`, it's a few lines long, and it is the reason why a length of 9 quintillion costs nothing:

```python
def clipped(offset, length, size):
    """How much of a request exists."""
    return min(length, max(0, size - offset))
```

(That's the idea in Python. In Rust, there's a second trap: `offset + length` may be larger than the largest number the machine can hold. So it's never computed like that. It's always the size minus the offset.)

And the requester is told. If it asked for 4 KiB and got 100 bytes, that's not an error. It's a fact about the file, "the end is here", and the parser can say what's missing.

A file can also change while it's being read. If it's still growing, its last block isn't kept, because the block would go on being short after the file has become longer.

## Data that isn't there

Now the harder case. Your model is in a gzip file. The parser wants bytes 0 to 7 of the model. They aren't anywhere on the disk. They have to be made.

The simple solution is to unpack everything into a temporary file first. For an archive of 40 GB, that means 40 GB of space and some minutes, for eight bytes. And there's a nastier problem: some files are made to unpack into far more than they are. A file of ten megabytes can hold ten gigabytes of zeros.

So a decoded source in pparse is lazy. It's a recipe, and nothing happens until somebody reads. Then the codec runs just until the wanted bytes have come out.

*What breaks this?* Reading backward. Most codecs work like a story that refers to itself: "repeat the 20 bytes that came 300 bytes ago". To know what's at byte 20 million, you must have been through the 20 million before it. If a parser reads something at the end and then something near the start, everything would have to be unpacked again.

Two ideas solve this together:

<figure>

![A window of 16 MiB in memory, and checkpoints at every mebibyte from which decoding can start again](../../diagrams/pparse-window.svg)

<figcaption>What's behind the window is forgotten. The way back to it isn't.</figcaption>
</figure>

The first is a **window**. The last 16 MiB of what was decoded stay in memory. That covers most steps backward, since they're usually short. With many packed files, it's 64 MiB for all of them together, and those that were read the longest ago lose theirs first.

The second is a **checkpoint**. After about every mebibyte, the codec writes down all it would need to go on from there. For `deflate`, the method in gzip and ZIP, that's the last 32 KiB of output and a few numbers. To read something that has left the window, the driver goes to the last checkpoint before it and starts there.

## Watch it happen

`letters.gz` is 64 MiB of random letters, packed. This script reads 14 letters each at four places, and asks the driver how much it had to decode for them:

```python
# rewind.py
...
for at in (60, 20, 21, 63):
    text = driver.read_range(Extent(data, at * MIB, 14))
...
```

```console
$ python3 rewind.py
opened: 64 MiB decoded, 62 checkpoints
at 60 MiB: 'n pd yvmzfr el',  0.7 MiB decoded, 1 restarts
at 20 MiB: 'zld jl rdwlonb',  0.6 MiB decoded, 1 restarts
at 21 MiB: 'pvnvn ffwaj wq',  0.6 MiB decoded, 1 restarts
at 63 MiB: 'oahakh eiokzg ',  0.6 MiB decoded, 1 restarts
```

Opening the file decoded all of it once, because a gzip file ends with a checksum and somebody has to check it. In passing, that left 62 checkpoints. After that, the driver looked at the start again to find out what kind of data this is.

Now the four reads. Each cost one restart and less than a mebibyte, wherever it was. Going back from 60 MiB to 20 works like that, and so does jumping forward from 21 to 63: if there's a checkpoint between the place where the decoder is and the place that's wanted, it starts from there. The first read is the best example. The decoder was at the start of the file, and without checkpoints it would have had to go through 60 MiB of random letters to fetch 14 of them.

A driver that only went back to checkpoints, and decoded its way forward, would give the same letters. It would just take 60 times as long for the first read.

> **Aside.** That is how most performance problems look from the inside. Nothing is broken, no test fails, and every line does what its comment says. You find them by counting, not by reading.

## A disk that is mostly not there

A codec makes its output from the beginning to the end. That's the wrong tool for the image of a virtual disk. The disk can have a tebibyte, of which the file holds some gigabytes, cut into blocks and in any order. To read a partition near the end, a codec would first have to make
everything before it, and most of that would be zeros.

So there's a third kind of derived source beside the codecs and `join`: a **mapped source**. The driver doesn't ask a plugin for bytes. It asks *where* they are, and the plugin looks it up in the tables of the image and answers with a list of pieces:

| Piece | Meaning |
| --- | --- |
| `span` | they lie in the file, here |
| `fill` | they are all this value, usually zero |
| `codec` | they are packed, and this codec unpacks them |
| `missing` | they aren't there, for this reason |

The driver reads the pieces itself, so the plugin never touches the contents. An answer can cover far more than was asked for: half a tebibyte of nothing is one piece. The driver keeps the last 65,536 pieces and 1,024 unpacked blocks, whatever the size of the disk, and asks again for the rest.

The pieces help in another way, too. A search knows where nothing is. It steps over a long run of zeros without making a single one, so a hunt through a nearly empty disk takes as long as what's in it.

> **Aside.** The test for this has a made-up disk of 1 TiB with one block near its end. Reading that takes one question to the plugin, and less than 512 KiB of the file. Searching all of it takes fewer than 300 questions.

## What the loop around a codec guards against

A codec is a plugin like any other, so its steps are checked like any others. But it's a plugin that produces data without end, and this calls for some guards of its own:

| Danger | Guard |
| --- | --- |
| Ten megabytes that unpack into ten gigabytes | Decoding only goes as far as somebody reads, and what's behind the window is let go. |
| A codec that runs and never produces anything | After 100,000 steps without a byte, the driver ends it: `codec makes no progress`. |
| A recipe for a recipe for a recipe... | At most 16 derived sources on top of each other. |
| Many packed files open at once | At most four codecs keep their notes to themselves. The others have to hand them over. A hunt has at most two with much output, and a third makes it forget one and start that again. |
| A damaged stretch in the middle | It's recorded as a **hole**. A read stops in front of it, and no zeros are made up to fill it. |

The last one matters more than it looks. A decoder that hits damage could fill the gap with zeros and carry on. The tensor would have the right shape, and a stretch of it would be wrong without a word. A short answer is honest. The reader learns that something is missing, and where.

The limit of 16 sources has a twin. In a damaged file system, a file can be the file system itself, as a plain stretch of the disk. Nothing is unpacked there, so no source is made, and the first limit never sees it. The driver therefore also counts the parsers that begin inside one another, and stops at 16.

> **Rule.** Never let a number from the file decide how much memory you use. And never make up a byte.

## Where it is in the code

| What | Where |
| --- | --- |
| files, blocks, reading ahead | `pparse-platform/src/lib.rs`, the struct `Source` |
| files mapped into memory | `pparse-platform/src/mmap.rs` |
| answering a request for bytes | `serve_bytes` in `driver.rs`: all the ranges of a request, or none |
| running a codec | `derived_fill`, `derived_step` in `driver/derive.rs` |
| going to a checkpoint, back or forward | `derived_restart` in the same file |
| disks and other mapped sources | `driver/map.rs` |
| the frame that codecs are written in | `pparse-sdk/src/codec.rs` |

## Summary

Reads are joined, rounded up and remembered, so a parser can ask for tiny pieces without paying for each. A length is cut down to what exists before it's used. Packed data is decoded on demand, with a window of 16 MiB for short steps back and a checkpoint after each mebibyte for long ones. Damage leaves a hole and never invented bytes.

All these bytes turn into facts sooner or later. The next chapter is about where the facts go.

## Try it

1. Change the places in `rewind.py` to `(20, 22)`. How much is decoded for the second one, and why isn't it 2 MiB?
2. A parser wants to read a table backward, entry by entry, in 40-byte pieces. Which of the three places does most of the work?
3. The decoder is at 20.0 MiB, and you want a byte at 20.5. The next checkpoint is at 20.1. What should the driver do? *(Either way is right. Starting from a checkpoint means setting up the decoder again with its last 32 KiB, and that has a price, too. Look up in `derived_fill` where the line is drawn.)*
