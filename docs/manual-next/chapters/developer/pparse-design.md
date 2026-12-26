# The design of pparse

In 1972, David Parnas published a paper about a program that hardly anyone needed. It took a list of titles and printed an index in which every title appeared once for each of its words. A good
programmer, Parnas said, could build it in a week or two.

The program wasn't the point. Parnas cut it into parts twice. The first way followed the work: one part to read the titles, one to shift the words around, one to sort, one to print. Most people would do it like that, then and now. The second
way began with a list of things that were hard to decide or likely to change, such as how the titles are kept in memory, and gave each of them a part of its own to hide in.

Both programs worked. Then Parnas asked what happens when somebody changes their mind about how the titles are kept. In the first one, every part had to be rewritten. In the second, one did.

> **The question.** pparse is cut into a host, a core, a platform and dozens of plugins. Why along these lines? What is hidden behind each of them, and what does it cost?

## A parser in six lines

The best way to understand a design is to start without it. Here is a parser for Safetensors, whole and complete. The format begins with a length in eight bytes, then that much JSON:

```python
# toy.py
import json
import sys


def parse(path):
    with open(path, "rb") as f:
        size = int.from_bytes(f.read(8), "little")
        header = json.loads(f.read(size))
    return {name: t["shape"] for name, t in header.items()}


print(parse(sys.argv[1]))
```

```console
$ python3 toy.py model.safetensors
{'a': [2], 'b': [2]}
```

It's correct, it's short, and if this is all you need, it's all you should write. Now hand it a file of another kind, the way it happens when somebody renames things:

```console
$ python3 toy.py bert.onnx 2>&1 | tail -1
MemoryError
```

The first eight bytes of an ONNX file aren't a length. The toy took them for one anyway, and asked Python for more memory than any computer has. It's lucky that the number was absurd. A merely large one would have been granted.

That's the first case that hurts. There are more, and each of them pushes on the toy in a different place. We'll go through them in turn, and each time pparse's answer is one new part.

## Six problems, six parts

**The file lies about its size.** The toy reads what it's told to read. The remedy isn't to check this one number, because the next format has forty of them. The remedy is that a parser no longer reads at all. It asks for a range, and somebody
who knows how long the file is decides what to hand out. That somebody is the **sources**.

**The file isn't finished.** It's still downloading, or it was cut. A function that calls `read` can only wait or give up, because it's in the middle of its work and its memory is a stack of half-done function calls. So parsers are written as **steps**: do a little, say what you need,
return. The part that calls them again and again is the **driver**.

**The header is as large as the memory.** The toy gives its result at the end. A step gives what it has found so far, and lets go of it. It ends up in the **store**, which is built for millions of small facts.

**The file is inside another file.** Safetensors in a ZIP in a tar in a gzip. No parser should know the others exist. So a parser may say "there's a thing here that isn't mine", and the **scanner** finds out whose it is.

**The bytes are packed.** Inside that gzip, offset 72 of the model isn't at any offset of the file. A **codec** unpacks it, and the result is a source like any other. Whoever reads from it can't tell the difference.

**You don't trust the parser.** The toy can open any file on your disk, since it's a program like any other. The new kind of parser needs nothing but messages, so it can be put where nothing else exists. Three **loaders** provide the
places: inside the program, in a sealed box, or in a process of its own.

Look at what each of these parts hides. Nobody but the sources knows how bytes are fetched. Nobody but the driver knows in which order things happen. Nobody but the store knows how facts are kept. When one of these
decisions changes, one part changes. Parnas would recognize it.

## The parts together

<figure>

![The pparse host with its core and platform, and three kinds of plugins below](../../diagrams/pparse-overview.svg)

<figcaption>The host has two layers. The upper one can't touch the computer, the lower one can't do anything else.</figcaption>
</figure>

The host itself is cut once more. The **core** has the parts that think: the driver, the store, the scanner, and the encodings in which things are written down. It doesn't know what a file is. It can't: it's compiled without the part of the Rust library that would let it open one. The **platform**
has the parts that touch the computer, and as little thinking as possible.

This cut has a practical reason. Code that thinks can be tested with a few bytes in memory, on any computer, with the same result every time. Code that touches the world can't. Keep them apart, and most of the program is on the easy side.

## Who may know about whom

A drawing of boxes is only a promise. What keeps it is that the compiler is told which part may use which:

<figure>

![Layers of crates: the command on the platform on the core, the plugins on the SDK, both sides on the message crate](../../diagrams/pparse-crates.svg)

<figcaption>A crate is Rust's word for a separately built piece of a program.</figcaption>
</figure>

The most important thing here is an arrow that isn't there. No plugin points to the host, and no part of the host points to a plugin. All that the two sides have in common are the messages, and those are described in a document that belongs to neither: `spec/` in the pparse source. It says to the byte what a message looks like, so a plugin can be written in a language that the authors of pparse have never used.

That document also made it possible to write the host twice, once in Rust and once in Python. Two programs that share a specification and no code are a good test of the specification.

> **Aside.** The messages are CBOR, a compact binary cousin of JSON with a published standard (RFC 8949). For every value, pparse allows exactly one way to write it. So two messages mean the same thing if their bytes are the same, and comparing results becomes comparing files.

## Four promises

From the parts and the walls between them follow the promises that the rest of the machinery relies on:

| Promise | Who keeps it |
| --- | --- |
| The result doesn't depend on how the bytes arrived: in which pieces, in which order, or how slowly. | parsers, and the tests check it |
| What was found stays valid. More bytes can add to a result, not contradict it. | the driver and the store |
| A plugin's step counts completely or not at all. | the driver |
| Everything that's missing is said to be missing. | everyone |

The second has a consequence that surprises people. pparse never waits for the whole file before it says something, and it never has to take anything back. That's why you can look at the first tensors of a file that's still arriving.

## What it costs

None of this is free, and the toy shows what the price is.

**Parsers are harder to write.** Six lines have become 642 for Safetensors. Most of the difference is checks that the toy doesn't make, but some of it is the form: a parser that can stop anywhere has to know at all times where it is.

**Messages take time.** Every step is written as bytes and read again, even when both sides sit in the same program. A parser that calls `read` and keeps going has none of that. The next chapters show how the price is kept low: large steps, notes that stay with the plugin while things go well, and reads that are joined.

**Walls take more time.** The same parsers in a sealed box need several times as long:

```text
yolo11n.pt, native plugins          0.32 s
yolo11n.pt, WebAssembly plugins     1.76 s
```

(Measured on one desktop computer, so take the ratio and not the seconds.)

If you read files that you made yourself, with a library that comes with the format, you need none of this. The design earns its price with files that are large, damaged, nested, or from somebody you've never met.

> **Rule.** Cut a program where something is likely to change or to go wrong, not where one step of the work ends and the next begins.

## Summary

Each part of pparse hides one decision. The sources hide how bytes are fetched, the driver what happens when, the store how facts are kept, the scanner who is responsible, the codecs how data was packed, and the loaders where a parser runs. The core thinks and can't touch the computer. The platform touches it and doesn't
think. Plugins see neither, only messages. The cost is parsers that are harder to write and some time for every message.

That's the building seen from outside. Now we'll follow somebody through it.

## Try it

1. Make a file for `toy.py` that starts with a length of 5,000,000,000 and is otherwise nearly empty. What happens to your computer's memory? *(Python sets aside room for 5 GB first, then finds there's nothing to read.)*
2. Which part of pparse would you have to change to read files from a web server? Which ones would you not have to look at? *(The sources, and a loader for them. No parser, not the driver, not the store.)*
3. Somebody proposes that a parser may call another parser directly, to save a message. Name two of the four promises that would be harder to keep.
