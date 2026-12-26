# Tensors on disk

You have a ticket for row 3, seat 2. The theater has rows of four seats, and tonight, for reasons nobody
explains, the staff have carried all the seats out to the parking lot and stood them in one long line. Where is yours?

If you know that they were taken out row by row, starting with the first, it's easy. Two full rows come before
yours, which makes eight seats, and then one more in your own row. Skip nine, and sit down.

That's the whole of this chapter. A file is the parking lot: one long line, with no rows in it. A tensor is the
theater. Everything a format says about a tensor is there to let you walk to the right seat.

> **The question.** A file is a line and a tensor has rows, columns and often more. What has to be written
> down so that the tensor can be rebuilt, and what happens if it's read back the wrong way?

## Four facts

A **tensor** is a grid of numbers. With one row it's what mathematicians call a vector, with rows and
columns a matrix, and beyond that people simply say tensor. A color photo is one, with
three dimensions: height, width and color.

Here is the parking lot from before, as a file. Each seat has a number that says where it belongs: 302 is row 3, seat 2.

```console
$ xxd -g2 -c8 -e seats.dat
00000000: 0065 0066 0067 0068  e.f.g.h.
00000008: 00c9 00ca 00cb 00cc  ........
00000010: 012d 012e 012f 0130  -.../.0.
```

The options ask for pairs of bytes, little-endian, four pairs to a line. To find your seat without
that friendly layout, you need four facts:

| Fact | Here | Its usual name |
| --- | --- | --- |
| What kind of number is it? | 16-bit whole number, 2 bytes | **dtype**, for data type |
| How many rows, and how many in each? | 3 and 4 | **shape**, written [3, 4] |
| Which was carried out first? | rows, each from left to right | the order |
| Where does the line begin? | at the start of the file | the offset |

And then it's arithmetic. Row 3, seat 2, counted from 0 as programs do, is row 2, seat 1:

```text
place in the line = 2 × 4 + 1 = 9
place in the file = 9 × 2 bytes = 18, or hex 12
```

```console
$ xxd -s 18 -l 2 -g2 -e seats.dat
00000012: 012e                                     ..
```

Hex `012e` is 302. That's your seat.

With more dimensions, you do the same thing more often. For shape [2, 3, 4], a step in the first dimension skips 12 numbers, a step in the
second 4, and a step in the last just 1. Those step sizes are called **strides**. Each is the product of all the dimensions that come
after it.

## How much room does it take?

Multiply the dimensions, then multiply by the size of one number. You'll do this so often that it becomes a reflex, because it's the
best check there is on whether a file makes sense. A tensor of shape [512, 64] in 32-bit floats needs 512 × 64 × 4 = 131,072
bytes. If a file sets aside anything else for it, something is wrong.

These are the types you'll meet most:

| Name | Bytes | What it is |
| --- | ---: | --- |
| `F32` | 4 | The ordinary float, good for about 7 digits |
| `F16` | 2 | A half-size float: about 3 digits, and nothing above 65,504 |
| `BF16` | 2 | The other half-size float: about 2 digits, but the range of `F32` |
| `I64`, `I32` | 8, 4 | Whole numbers, such as positions and counters |
| `I8`, `U8` | 1 | Small whole numbers, often standing in for floats |
| `BOOL` | 1 | Yes or no, with a whole byte to say it in |

`BF16` has an unusually simple recipe: take an `F32` and throw away the last two bytes. The digits suffer, and the range
stays. Training a network turns out to care far more about range than about digits. The "B" is for Google Brain, the team that
made it popular.

Two edge cases will trip you up sooner or later. The shape `[]` has no dimensions and holds *one* number, not none, because the
product of nothing is 1. And a shape with a 0 in it, such as [0, 5], holds nothing at all and is
perfectly legal.

## When rows and columns trade places

*What if the staff had carried out the seats column by column?* Then the same line of seats would need a different sum: all the
first seats would come first, 101, 201, 301, then all the second ones.

Both habits exist. Going row by row is called **C order**, after the programming language, and going column by column is
**Fortran order**, after an older one. Fortran was made for scientists in the 1950s, and a good deal of the numerical code underneath
today's tools still thinks in columns.

If you mix the two up, nothing complains. The bytes are fine, the count is right, and you get a grid of the
right size with every number in the wrong seat:

```python
# orders.py
import struct

seats = struct.unpack("<12h", open("seats.dat", "rb").read())
print("by rows:   ", [seats[r * 4:r * 4 + 4] for r in range(3)])
print("by columns:", [seats[r::3] for r in range(3)])
```

```console
$ python3 orders.py
by rows:    [(101, 102, 103, 104), (201, 202, 203, 204), (301, 302, 303, 304)]
by columns: [(101, 104, 203, 302), (102, 201, 204, 303), (103, 202, 301, 304)]
```

The second reading isn't an error message. It's garbage that looks like data, which is much worse. A model loaded like that will run without a complaint
and talk nonsense.

Formats have their own opinions here as well. GGUF lists the dimensions from the fastest to the slowest, so a tensor that PyTorch calls
[512, 64] is written down as 64, 512. The numbers don't move an inch. Only the label is reversed, and a careless reader ends up transposing half the model.

> **Rule.** A wrong shape often gives a plausible answer. Check the number of bytes first, then check the values against something
> you already know.

## Why the walls line up

Look inside enough model files and you'll notice empty bytes between tensors, usually just enough to make the next one start at a
multiple of 32 or 64. They have a purpose.

Processors read memory in fixed blocks, commonly of 64 bytes. A number that sits across the border between two blocks takes two reads.
A format that starts every tensor on a border lets a program use the file where it lies, without first copying it somewhere
tidier. That trick is called **memory mapping**: the operating system pretends that the file is already in memory, and fetches each piece when
somebody looks at it. It's how a 40 GB model can appear to load in a second.

So when a format chapter says "aligned to 32", read it as: *there may be a few meaningless bytes here, and that's on purpose*.

## Summary

To rebuild a tensor you need its dtype, its shape, the order and the offset. The position of an element is the sum of each index times its stride.
The size in bytes is the product of the shape times the size of one number. Get the order wrong, and you get
believable nonsense instead of an error.

You could now read a tensor out of a file with a pencil. Before doing so, there's a question that deserves
an honest answer. Every one of these formats has an official library that needs one line of code. Why not just use it?

## Try it

1. Where in `seats.dat` is row 2, seat 4? *(Row 1, seat 3 from zero: 1 × 4 + 3 = 7, so byte 14. It says `cc 00`, which is 204.)*
2. How many bytes does a tensor of shape [32, 3, 6, 6] take in `F32`? And in `BF16`? *(13,824 and 6,912.)*
3. A tensor takes 4,096 bytes and has the shape [32, 64]. Which types could it have? *(Two bytes each: `F16`, `BF16`, `I16` or `U16`. The size can't tell you which.)*
