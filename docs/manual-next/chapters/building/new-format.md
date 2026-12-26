# Working out a new format

Andrew Tridgell wanted Linux computers to share files with Windows computers, and nobody would say how Windows did it. In 2003 Tridgell explained how it was worked out anyway, with a story about a French café.

You sit in a café in France, and you don't speak French. You're hungry. So you listen to the next table. Someone says a word to the waiter, and gets a coffee. You write it down. After a few days you have a list of words, and of what came after them. But some things nobody ever orders while you're there. So you go on to say words yourself, any words, and see what the waiter does. If you get it wrong, the waiter swears, and even that's useful, because a waiter swears differently at a word that doesn't exist than at a dish that's sold out.

In the end you've got a list, and you give it to a friend. If the friend gets coffee too, the list is right.

This is how you work out a file format. You need no secret documents, and you don't have to take the program apart. You need patience, and a waiter.

> **The question.** How do you get from a file that nobody has described to a description that somebody else could use?

## Our waiter

A program called `espresso.py` comes with this chapter. It writes files that end in `.mug`. We'll act as if we couldn't look inside of it. All we can do is order something:

```console
$ python3 espresso.py one.mug a:F32:2=1,2
$ xxd one.mug
00000000: 4d55 471a 0100 0100 0161 0101 0200 0000  MUG......a......
00000010: 0000 803f 0000 0040 467a c63d            ...?...@Fz.=
```

We ordered a tensor `a` with the type F32 and two numbers, 1 and 2. We got 28 bytes.

> **Aside.** With a real program, first read the documentation, the license and the laws of your country. What you may do with someone else's file differs. And look around: very often, somebody has already done half of the work and published it.

## Listen first

What can we recognize without doing anything? `4d 55 47` is `MUG`, so there's a signature, with `1a` after it. At byte 9 there's `61`, which is `a`, the name. At byte 16 there's `00 00 80 3f`, and that's the number 1 as a 32-bit float. You know that one by now. After it comes the 2.

All the rest are candidates. `01 00` twice, `01`, `01 01`, `02 00 00 00`. And four bytes at the end that look like nothing at all.

It's tempting to guess now. *The 2 is the number of values, surely.* It may well be. But there are five bytes with a 1 in them here, and all of them look the same. That's the trouble with small files: everything's a 1.

## Change one thing

So order something else, and change only one thing. This time the values are different, and nothing else:

```console
$ python3 espresso.py values.mug a:F32:2=1,5
$ cmp -l one.mug values.mug
23   0 240
25 106 257
26 172 306
27 306 301
28  75 223
```

`cmp -l` prints every byte that's different, and counts from 1. Byte 23 belongs to the second number, so that was to be expected. But the last four have changed too. We didn't touch anything there.

So the end of the file depends on what's in front of it. That smells like a **checksum**: a number that's computed from the contents, so that damage can be noticed. The usual suspect with four bytes is CRC-32. Let's ask:

```python
# checksum.py
import zlib

d = open("one.mug", "rb").read()
print("computed:", zlib.crc32(d[:-4]).to_bytes(4, "little").hex())
print("stored:  ", d[-4:].hex())
```

```console
$ python3 checksum.py
computed: 467ac63d
stored:   467ac63d
```

First try. In real life, it might be a different polynomial, or cover only a part of the file, and then it's a long afternoon.

Next, a longer name.

```console
$ python3 espresso.py name.mug abc:F32:2=1,2
$ xxd name.mug
00000000: 4d55 471a 0100 0100 0361 6263 0101 0200  MUG......abc....
00000010: 0000 0000 0000 0000 0000 0000 0000 0000  ................
00000020: 0000 803f 0000 0040 a62a eed9            ...?...@.*..
```

Three things have happened. Byte 8 has gone from 1 to 3, so it's the length of the name. Everything after the name has moved by two. And now there's a gap: the table ends at byte 18, but the numbers begin at 32. Before, they began at 16, right behind the table. *So why the gap?* 16 and 32. The data seems to begin at a multiple of 16.

One more, with a different type and two dimensions:

```console
$ python3 espresso.py shape.mug a:I8:2x3=1,2,3,4,5,6
$ xxd shape.mug
00000000: 4d55 471a 0100 0100 0161 0402 0200 0000  MUG......a......
00000010: 0300 0000 0000 0000 0000 0000 0000 0000  ................
00000020: 0102 0304 0506 251b e5de                 ......%...
```

After the name there's `04`, where there was a `01`. That's the type. Then comes `02`, the number of dimensions, and then the dimensions, 2 and 3, with four bytes each.

And finally two tensors:

```console
$ python3 espresso.py two.mug a:F32:2=1,2 b:F32:1=7
$ xxd two.mug
00000000: 4d55 471a 0100 0200 0161 0101 0200 0000  MUG......a......
00000010: 0162 0101 0100 0000 0000 0000 0000 0000  .b..............
00000020: 0000 803f 0000 0040 0000 0000 0000 0000  ...?...@........
00000030: 0000 e040 1809 2354                      ...@..#T
```

At byte 6 there's a 2 now, and so that's the number of tensors. The tables stand one after the other, and then the data, in the same order, each at a multiple of 16.

## What we have

| Bytes | Meaning | How we know |
| --- | --- | --- |
| 0–3 | `MUG` and `1a` | the same in all files |
| 4–5 | 1 | **never changed**; probably a version |
| 6–7 | number of tensors | changed with it |
| | *for each tensor:* | |
| 1 byte | length of the name | changed with it |
| | the name | |
| 1 byte | type: 1 is F32, 4 is I8 | changed with it |
| 1 byte | number of dimensions | changed with it |
| 4 each | the dimensions | changed with them |
| | *then:* | |
| | zeros up to a multiple of 16, and the data | for each tensor, seen in four files |
| last 4 | CRC-32 of all before | computed |

The third column is the one that people leave out, and it's the most valuable. Look at the second line. We *think* it's a version, but no order that we could place has ever changed it. Someone who knows that can keep an eye on it. If the table just says "version", they'll believe it.

There are gaps too, and they should be in the notes. What are types 2 and 3? What about a tensor without dimensions? What if a name has more than 255 letters? Nobody has ordered that yet.

## The friend in the café

The list is right if a friend can use it. The friend is a program that knows only our table, and has to explain every byte:

```python
"""Explain every byte of .mug files, or say where it fails: read_mug.py FILE ..."""
import math
import struct
import sys
import zlib

SIZES = {1: 4, 4: 1}

for path in sys.argv[1:]:
    data = open(path, "rb").read()
    assert data[:4] == b"MUG\x1a", "not a .mug file"
    version, count = struct.unpack_from("<HH", data, 4)
    assert version == 1, "version %d" % version
    at, tensors = 8, []
    for _ in range(count):
        n = data[at]
        name = data[at + 1 : at + 1 + n].decode()
        code, dims = data[at + 1 + n], data[at + 2 + n]
        at += 3 + n
        shape = struct.unpack_from("<%dI" % dims, data, at)
        at += 4 * dims
        tensors.append((name, code, shape))
    for name, code, shape in tensors:
        start = at + -at % 16
        assert not any(data[at:start]), "something is hidden in the gap at %d" % at
        at = start + math.prod(shape) * SIZES[code]
        print("%s: %s, type %d, %s at %d" % (path, name, code, list(shape), start))
    checksum = zlib.crc32(data[:at]).to_bytes(4, "little")
    assert data[at : at + 4] == checksum, "the checksum is wrong"
    assert at + 4 == len(data), "%d bytes are left over" % (len(data) - at - 4)
```

Look at the three `assert` lines at the end of it. They're there to fail. There may be nothing in the gaps but zeros. The checksum has to be right. And no byte may be left over. If one of our ideas is wrong, some file is going to trip over it.

```console
$ python3 read_mug.py one.mug values.mug name.mug shape.mug two.mug
one.mug: a, type 1, [2] at 16
values.mug: a, type 1, [2] at 16
name.mug: abc, type 1, [2] at 32
shape.mug: a, type 4, [2, 3] at 32
two.mug: a, type 1, [2] at 32
two.mug: b, type 1, [1] at 48
```

But these are the files that we've made the table from. Of course they fit. The real test is files that we haven't seen:

```python
# many.py
import random
import subprocess
import sys

r = random.Random(1)
files = []
for i in range(50):
    order = []
    for j in range(r.randint(1, 9)):
        shape = [r.randint(1, 7) for _ in range(r.randint(1, 4))]
        name = "t%d" % j + "x" * r.randint(0, 40)
        shape, dtype = "x".join(map(str, shape)), r.choice(["F32", "I8"])
        order.append("%s:%s:%s=%d" % (name, dtype, shape, r.randint(-9, 9)))
    files.append("random%d.mug" % i)
    subprocess.run([sys.executable, "espresso.py", files[-1], *order], check=True)
command = [sys.executable, "read_mug.py", *files]
out = subprocess.run(command, capture_output=True, text=True)
tensors = len(out.stdout.splitlines())
print(len(files), "files,", tensors, "tensors,", out.stderr or "nothing unexplained")
```

```console
$ python3 many.py
50 files, 223 tensors, nothing unexplained
```

Now it's more than a guess.

> **Rule.** A description of a format is a claim. Test it with files that it wasn't made from.

## When there's no waiter

Often you have files, but no program that makes them. Then you can't order, only listen. It takes longer, and it still works.

**Get many files, and compare them.** What's the same in all of them is structure. What differs is content.

**Look for numbers that you know.** The size of the file, or of the rest of the file. Shapes like 768, 3072 or 32000. The offset where something begins. If you find one of these as four or eight bytes, you've found a field.

**Look at the usual plans.** Most formats are a list with data behind it, or a protobuf, or a FlatBuffer, or a ZIP. It's rare that somebody invents something completely new, and so a stranger is usually a relative of someone you know.

**Count the bytes that you've explained.** 60% is a good day. It's also a number that you can put in a report.

## Summary

Change one thing, see what changes with it, and write down how you know. Keep what you've seen apart from what you suppose. Then have a program explain every byte of files that you've never looked at. Without a program that writes the format, you compare many files, and look for numbers that you know.

We now have a description that works, and a script that prints a few lines. It would be nicer if pparse could read these files, with everything that comes with it.

## Try it

1. In `one.mug`, there are 16 bytes before the data. How could you have found out with a single order that the data begins at a multiple of 16, and not always at byte 16? *(Order a longer name. That's what we did.)*
2. How would you find out what the types 2 and 3 are? *(Order all the types that the program knows. If it doesn't have more, look for older or newer versions of the program.)*
3. You find a field that's always as large as the file minus 12. What is it likely to be, and what are the 12 bytes? *(The length of what follows. The 12 bytes are the length field itself and what's in front of it.)*
