# Writing a parser

<!-- files from: new-format -->

In April 2014, people all over the world were told to change their passwords. The reason was a small part of a program that's used for secure connections. A computer could ask another one, "Are you still there? If so, answer with this word: *lamp*. It has 4 letters." The other one answered: "lamp".

But you could also say: "Answer with this word: *lamp*. It has 64,000 letters." And the other computer took you by your word. It sent `lamp`, and then 63,996 more bytes that happened to be next to it in memory. There might be anything in them, passwords and secret keys included. The bug was named Heartbleed.

The program was good, and many people had looked at it. It was missing a single question: *Is there really that much?*

Every parser that you'll ever write reads a length that somebody else has written down. So this question will be with us for the whole chapter.

> **The question.** What does it take to teach pparse a new format, and to have it survive files that lie?

## What a parser has to do here

In the last chapter, we worked out the `.mug` format, and wrote a script that reads it. The script opens the file, reads all of it, and stops at the first thing that's wrong. That's fine for a script.

A **plugin** for pparse works differently in three ways. You've met the reasons for them in earlier chapters.

- **It doesn't open the file.** It asks the host for bytes, and gets them. So it doesn't matter whether they come from a disk, out of a ZIP or from the middle of a program.
- **It doesn't read more than it needs.** The table is at the start. The numbers can stay where they are.
- **It keeps what it has.** If the file is cut off after the third tensor, three tensors are reported.

## The skeleton

A plugin is asked for two things. `manifest` says who it is, and how to recognize its files. `step` does the work.

It's called `step` because it's called several times. Each time, it gets what it has asked for, and answers with what it's found, and what it wants next. It never waits for anything. Our plugin needs two steps: one to ask for the start of the file, and one to read it.

Here it is, all of it:

```python
#!/usr/bin/env python3
"""A pparse plugin for .mug files."""
import math
import struct

from thirdparty.pparse import msg, sdk
from thirdparty.pparse.cbor import PairMap, Span

TYPES = {1: ("F32", 4), 4: ("I8", 1)}
FIRST = 4096  # bytes to ask for at first; a longer table is asked for again


class Mug(sdk.Plugin):
    def manifest(self):
        return msg.Manifest(
            id="mug", version="0.1.0", kind="rpc", abi_version=1, architecture=None,
            roles=["parser"],
            identification=msg.Identification(
                extensions=[".mug"], magic=[(0, b"MUG\x1a")], rank="magic",
                supersedes=[], load_policy=msg.Full(), claims=[], container=None),
            profiles=[], unipath_drivers=[], value_layout_cddl=None,
            runtime_requirements=[],
        )

    def step(self, input, fixed):
        span = input.span
        if not input.windows:  # the first call: nothing has been read yet
            return self.ask(span, FIRST)
        data = bytes(input.windows[0].data)
        try:
            table, at = read_table(data)
        except (IndexError, struct.error):  # the table goes on behind what we have
            if len(data) < span.length and len(data) == input.state:
                return self.ask(span, 4 * len(data))
            return self.fail("truncated", "the file ends in its table of tensors")
        except ValueError as e:
            return self.fail("malformed", str(e))
        root = msg.SelfNode()
        about = PairMap([("version", 1), ("tensor_count", len(table))])
        ops = [msg.SetOp(root, [], about)]
        for name, code, shape in table:
            at += -at % 16
            dtype, size = TYPES.get(code, ("unknown", 0))
            length = math.prod(shape) * size
            here = msg.Local(len(ops))
            kept = max(0, min(length, span.length - at))
            value = PairMap([("name", name), ("dtype", dtype), ("shape", shape)])
            place = Span(span.source, span.offset + at, kept)
            ops.append(msg.AddOp(here.n, root, "tensor", place, value))
            if kept < length:
                what = "%d of %d bytes are there" % (kept, length)
                ops.append(msg.ErrorOp(here, msg.StepError("truncated", what)))
            at += length
        return msg.Output(None, ops, [], msg.Done(min(at + 4, span.length)))

    def ask(self, span, count):
        count = min(count, span.length)
        want = msg.Range(span.source, span.offset, count)
        return msg.Output(count, [], [msg.BytesReq(1, [want])], msg.Wait())

    def fail(self, code, message):
        return msg.Output(None, [], [], msg.Failed(msg.StepError(code, message)))


def read_table(data):
    """[(name, type code, shape)] and where the table ends."""
    magic, version, count = struct.unpack_from("<4sHH", data)
    if magic != b"MUG\x1a" or version != 1:
        raise ValueError("not a .mug file of version 1")
    at, table = 8, []
    for _ in range(count):
        n = data[at]
        code, dims = data[at + 1 + n], data[at + 2 + n]
        shape = list(struct.unpack_from("<%dI" % dims, data, at + 3 + n))
        name = data[at + 1 : at + 1 + n].decode("utf-8", "replace")
        table.append((name, code, shape))
        at += 3 + n + 4 * dims
    return table, at


if __name__ == "__main__":
    raise SystemExit(sdk.serve(Mug()))
```

## A walk through it

**The manifest.** `extensions` and `magic` are the two kinds of evidence you know from [Which format is this?](../formats/identification.md) The signature is at offset 0, and `rank` says that the magic number is the best evidence we have. `load_policy` with `Full` means: when you open the file, do it all.

**The first step.** `input.windows` holds the bytes that we asked for. At first, it's empty, so we ask. We want 4,096 bytes, or the whole file if it's smaller. `Wait` means: call me again when you have them.

**Reading the table.** `read_table` is almost the same as in our script. It gets bytes and returns a list. It's a normal function that knows nothing about pparse, and so you can test it on its own.

**Is there really that much?** The table may be longer than 4,096 bytes. Then Python complains that the data is too short, and we have to find out why. If there's more in the file, we ask for four times as much and start over. If there isn't, the file has been cut off.

**Saying what we found.** An `AddOp` adds a node to the tree. It has a kind, a place in the file, and a value. The place is a `Span`: source, offset and length. The numbers themselves aren't in it. If anyone wants them, the span says where they are.

**The lie.** The table says how long a tensor is. The file says how much is really there. `kept` is the smaller of the two, and if it's less than it should be, there's an `ErrorOp` on that tensor. This is the line that was missing in Heartbleed.

## Plugging it in

A plugin like this one is a program of its own, and pparse starts it. All it needs is a small text file that says how:

```console
$ mkdir plugins && cp mug.py plugins/
$ echo "exec ./mug.py" > plugins/mug.pparse-rpc
$ python3 espresso.py two.mug a:F32:2=1,2 weights:I8:2x3=1,2,3,4,5,6
$ pparse parse two.mug --plugins plugins
node @1:0+74 = 40003([["version", 1], ["tensor_count", 2]])
  tensor @1:48+8 = 40003([["name", "a"], ["dtype", "F32"], ["shape", [2]]])
  tensor @1:64+6 = 40003([["name", "weights"], ["dtype", "I8"], ["shape", [2, 3]]])
```

That's it. pparse has learned a new format, and we haven't touched pparse.

> **Aside.** If nothing happens, then `pparse plugins --verbose --plugins plugins` tells you why. The most common reason is that the script isn't executable. `chmod +x` helps.

It's also recognized under a wrong name, since we've given it a signature:

```console
$ cp two.mug holiday.jpg
$ pparse parse holiday.jpg --plugins plugins | head -1
node @1:0+74 = 40003([["version", 1], ["tensor_count", 2]])
```

## Now lie to it

A parser isn't finished when it reads good files. We'll cut the file off at two places, once inside of the last tensor, and once in the table.

```console
$ head -c 65 two.mug > cut.mug
$ pparse parse cut.mug --plugins plugins
node @1:0+65 = 40003([["version", 1], ["tensor_count", 2]])
  tensor @1:48+8 = 40003([["name", "a"], ["dtype", "F32"], ["shape", [2]]])
  tensor @1:64+1 = 40003([["name", "weights"], ["dtype", "I8"], ["shape", [2, 3]]])
    ! truncated: 1 of 6 bytes are there
$ head -c 20 two.mug > cut.mug
$ pparse parse cut.mug --plugins plugins; echo "exit $?"
node @1:0+20 [failed]
  ! truncated: the file ends in its table of tensors
exit 1
```

In the first case we get everything that's there, with a remark on the one that's damaged. In the second there isn't even a complete table, and it says so.

And here's a file with only eight bytes. It claims to have 65,535 tensors.

```console
$ printf 'MUG\x1a\x01\x00\xff\xff' > liar.mug
$ pparse parse liar.mug --plugins plugins; echo "exit $?"
node @1:0+8 [failed]
  ! truncated: the file ends in its table of tensors
exit 1
```

A careless parser would now have made room for 65,535 tensors. Ours fails on the first one, because it isn't there.

And a table that's longer than the first 4,096 bytes:

```console
$ python3 espresso.py big.mug $(for i in $(seq 300); do echo "tensor_number_$i:F32:2x2=$i"; done)
$ pparse parse big.mug --plugins plugins | grep -c "tensor @"
300
```

### A test that doesn't need ideas

These were the cases that came to mind. The others are the dangerous ones. So let a program cut the file at *every* place, and see if anything happens that shouldn't:

```python
# sweep.py
import subprocess

command = "pparse parse part.mug --parser mug --plugins plugins".split()
data = open("two.mug", "rb").read()
results = {}
for n in range(len(data) + 1):
    open("part.mug", "wb").write(data[:n])
    r = subprocess.run(command, capture_output=True, text=True)
    kind = "looks complete"
    if "[failed]" in r.stdout:
        kind = "failed, and says why"
    elif "!" in r.stdout:
        kind = "a tensor is cut"
    results.setdefault((r.returncode, kind), []).append(n)
for (code, kind), sizes in results.items():
    print("exit %d, %s: %d to %d bytes" % (code, kind, min(sizes), max(sizes)))
```

```console
$ python3 sweep.py
exit 1, failed, and says why: 0 to 33 bytes
exit 0, a tensor is cut: 34 to 69 bytes
exit 0, looks complete: 70 to 74 bytes
```

Nothing crashed, and nothing hung. But look at the last line. The file has 74 bytes, and at 70 it already "looks complete". The last four bytes are the checksum, and our plugin never looks at it. So if exactly this part is missing, nobody notices.

*Is that a bug?* It's a decision. To check a CRC you have to read the whole file, and with 100 GB you don't want to do that each time. But a missing checksum could be reported without reading anything. That's the second exercise.

> **Rule.** Test a parser with files that are broken in every way you can produce, and not only in those you can imagine.

## What we've left out

Our plugin has two steps and keeps all of the table in memory. That's all right for a table of a few kilobytes. For a format whose list doesn't fit, a plugin remembers where it was between the steps, and goes on from there. An example of it, `paragraphs.py`, comes with pparse.

Starting a separate program also takes a moment. pparse's own plugins are therefore written in Rust, and are either loaded directly or run in a sandbox. The messages are the same. So it's a good plan to write a plugin in Python first. If the format is worth it, you write it again in Rust, and use the Python version to check that both say the same.

And if a parser already exists for a part of your format, don't write it again. If there's JSON in it, ask the host for a JSON child. There's a ready-made example of that too, the one for Safetensors indexes.

## Summary

A plugin says who it is, and then answers in steps. It asks for bytes, adds nodes that say where things are, and puts errors where they belong. It doesn't believe any length before it has compared it to what's there. And you test it with everything that can go wrong, by machine if possible.

## Try it

1. What happens if a name in a `.mug` file isn't valid UTF-8? Look it up in the code. *(`"replace"` puts a � in the place of the bad bytes. You can still see the tensor. It would be even better to report it too.)*
2. Add an error on the root node if the last four bytes are missing. *(`at + 4 > span.length`, and then an `ErrorOp` with `msg.SelfNode()`.)*
3. A shape of 65535 × 65535 × 65535 × 65535: what does the plugin do with it? *(Python computes the length without overflowing, and compares it to the file. The tensor is reported as cut. In a language with 64-bit numbers, you'd have to check the multiplication first. That's been the cause of quite a few security holes.)*
