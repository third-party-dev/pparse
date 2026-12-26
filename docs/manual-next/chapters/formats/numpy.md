# NumPy

Five days before Christmas in 2007, Robert Kern sent out a proposal for storing a NumPy array in a file. Proposals of this kind usually describe their users with a phrase like "stakeholders". Kern's introduced four people: Neville Newbie, who has just started with Python; Annie Analyst, who wants to win over her doubtful colleague David; Simon Seismologist; and Polly Parallel.

And then comes a requirement one rarely sees written down. The format, it says, must be able to "be reverse engineered. Datasets often live longer than the programs that created them."

Nearly two decades later it's still the same format, and that sentence holds up. If this chapter were lost, you could work the format out from a dump.

> **The question.** What's the least a file must say about an array so that somebody can still read it when the program that wrote it is gone?

## A whole file

This one holds two rows of three numbers:

```console
$ xxd -g1 rows.npy
00000000: 93 4e 55 4d 50 59 01 00 76 00 7b 27 64 65 73 63  .NUMPY..v.{'desc
00000010: 72 27 3a 20 27 3c 66 34 27 2c 20 27 66 6f 72 74  r': '<f4', 'fort
00000020: 72 61 6e 5f 6f 72 64 65 72 27 3a 20 46 61 6c 73  ran_order': Fals
00000030: 65 2c 20 27 73 68 61 70 65 27 3a 20 28 32 2c 20  e, 'shape': (2,
00000040: 33 29 2c 20 7d 20 20 20 20 20 20 20 20 20 20 20  3), }
00000050: 20 20 20 20 20 20 20 20 20 20 20 20 20 20 20 20
00000060: 20 20 20 20 20 20 20 20 20 20 20 20 20 20 20 20
00000070: 20 20 20 20 20 20 20 20 20 20 20 20 20 20 20 0a                 .
00000080: 00 00 80 3f 00 00 00 40 00 00 40 40 00 00 80 40  ...?...@..@@...@
00000090: 00 00 a0 40 00 00 c0 40                          ...@...@
```

Try to read it before going on. The right-hand column does most of the work.

## The label on the jar

Think of homemade jam. A good label says what's inside and how much of it, in words, so that whoever finds the jar at the back of the cellar can read it without having met you.

<!-- $ xxd -g1 rows.npy -->
```hexdump 0-5=signature 6-7=version 8-9=length 10-126=label 127-127=line_end 128-151=values
00000000: 93 4e 55 4d 50 59 01 00 76 00 7b 27 64 65 73 63  .NUMPY..v.{'desc
00000010: 72 27 3a 20 27 3c 66 34 27 2c 20 27 66 6f 72 74  r': '<f4', 'fort
00000020: 72 61 6e 5f 6f 72 64 65 72 27 3a 20 46 61 6c 73  ran_order': Fals
00000030: 65 2c 20 27 73 68 61 70 65 27 3a 20 28 32 2c 20  e, 'shape': (2,
00000040: 33 29 2c 20 7d 20 20 20 20 20 20 20 20 20 20 20  3), }
00000050: 20 20 20 20 20 20 20 20 20 20 20 20 20 20 20 20
00000060: 20 20 20 20 20 20 20 20 20 20 20 20 20 20 20 20
00000070: 20 20 20 20 20 20 20 20 20 20 20 20 20 20 20 0a                 .
00000080: 00 00 80 3f 00 00 00 40 00 00 40 40 00 00 80 40  ...?...@..@@...@
00000090: 00 00 a0 40 00 00 c0 40                          ...@...@
```

The signature is `NUMPY` with an odd byte in front, `93`. That byte isn't valid in plain text, so no text editor's file will ever begin like this by accident. Then comes a version, 1.0, and a length, `76 00`, which is 118.

The label itself is a Python dictionary, written out as you'd type it:

| Key | Here | Means |
| --- | --- | --- |
| `descr` | `<f4` | little-endian (`<`), float (`f`), 4 bytes |
| `fortran_order` | `False` | row by row |
| `shape` | `(2, 3)` | two rows of three |

Those are the four facts from the chapter on tensors, in words. The fourth is the offset, and it isn't needed: the values start where the label ends.

Then there are a lot of spaces and a line end. They fill the label up so that the values begin at 128. The first version of the rules asked for a multiple of 16. NumPy uses 64 these days, for the same reason that GGUF leaves gaps.

## Read by hand

```python
# read_npy.py
import ast
import struct

with open("rows.npy", "rb") as f:
    assert f.read(6) == b"\x93NUMPY"
    major, minor = f.read(2)
    length = struct.unpack("<H", f.read(2))[0]
    label = ast.literal_eval(f.read(length).decode("latin1"))
    values = struct.unpack("<6f", f.read())

print(label, values)
```

```console
$ python3 read_npy.py
{'descr': '<f4', 'fortran_order': False, 'shape': (2, 3)} (1.0, 2.0, 3.0, 4.0, 5.0, 6.0)
```

Look at `ast.literal_eval`. The label is a piece of Python, so it would be natural to use `eval` and run it. That would work, right up to the day when a file has something other than a dictionary there. `literal_eval` only accepts plain values: numbers, texts, lists, dictionaries.

## Rows or columns

The same grid, saved column by column, differs in one word and in the order of the numbers:

```console
$ xxd -s 128 -g4 -e rows.npy
00000080: 3f800000 40000000 40400000 40800000  ...?...@..@@...@
00000090: 40a00000 40c00000                    ...@...@
$ xxd -s 128 -g4 -e columns.npy
00000080: 3f800000 40800000 40000000 40a00000  ...?...@...@...@
00000090: 40400000 40c00000                    ..@@...@
$ strings columns.npy | cut -c1-70
NUMPY
{'descr': '<f4', 'fortran_order': True, 'shape': (2, 3), }
```

You met this trap in Part 1. Here the file says which way it goes, so there's no excuse for falling in.

## Several at once

A `.npy` holds one array. The proposal says so firmly, and calls anything more "beyond the scope". But it also points out that you could put several of them in a ZIP. That's what a `.npz` is: a ZIP archive with a `.npy` for each array, and the names of the files are the names of the arrays.

```console
$ python3 -m zipfile -l sample.npz
File Name                                             Modified             Size
a.npy                                          1980-01-01 00:00:00          136
```

There was no need to invent a way to list things. ZIP already had one.

## The map

<figure>

![A .npy file as a strip, and a .npz as a ZIP with .npy files in it](../../diagrams/pparse/formats/numpy.svg)

<figcaption>One array with its label, and several of them in a ZIP.</figcaption>
</figure>

## The crack in the jar

An array can also hold arbitrary Python objects. There's no simple way to write those as bytes, so for them the format gives up and puts a pickle where the values would be. You already know what that can do.

NumPy refuses to load such files since 2019, unless you say `allow_pickle=True`. If you see that option in somebody's code, it's worth asking where the files come from.

Here's what pparse shows for one:

```console
$ pparse parse objects.npy | head -8 | cut -c1-110
node @1:0+305 = 40003([["version", [1, 0]], ["header_length", 118], ["data_offset", 128]])
  tensor = 40003([["name", "data"], ["dtype", "OBJECT"], ["descr", "|O"], ["shape", [4]], ["fortran_order", fa
  objects @1:128+177 = 40003([["protocol", 4]])
    array = "build"
      array = "call"
        global = 40003([["module", "numpy._core.multiarray"], ["name", "_reconstruct"]])
        array = "tuple"
          global = 40003([["module", "numpy"], ["name", "ndarray"]])
```

`|O` stands for "object". pparse goes on into the pickle and lists its instructions, without carrying any of them out.

## What pparse makes of it

```console
$ pparse parse columns.npy
node @1:0+152 = 40003([["version", [1, 0]], ["header_length", 118], ["data_offset", 128]])
  tensor @1:128+24 = 40003([["name", "data"], ["dtype", "F32"], ["descr", "<f4"], ["shape", [2, 3]], ["fortran_order", true], ["itemsize", 4], ["nbytes", 24]])
$ pparse get 'sample.npz#ns+npz:/a.npy#ns+numpy:/data' --bytes | xxd -g1
00000000: 01 00 00 00 02 00 00 00                          ........
```

An array in a `.npy` has no name, so pparse calls it `data`. In a `.npz` you go through the ZIP entry first.

> **Aside.** You'll seldom download a model as `.npy`. You'll find them all over the place *around* models, though: test inputs, embeddings, calibration data, the output of somebody's experiment. It's the notepaper of the field.

## Summary

A `.npy` file is a signature, a version, a length, a label in plain words and the raw numbers. The label gives the type with its byte order, the shape, and whether it goes by rows or columns. That's everything, and it's enough. A `.npz` is several of those in a ZIP. The only danger is in arrays of objects, which are pickles.

GGUF, Safetensors and NumPy make three variations on one idea. A few more follow, in brief.

## Try it

1. Write a `.npy` file without NumPy, for the numbers 1 to 4 as 16-bit integers, and load it with NumPy. *(`descr` is `<i2`. Fill up the label with spaces and end it with a line end.)*
2. The label says `>f8`. What is it, and how many bytes does each number take? *(A big-endian float of 8 bytes.)*

## Reference

| Offset | Size | What it is |
| --- | --- | --- |
| 0 | 6 | `93 4e 55 4d 50 59` |
| 6 | 2 | version: 1.0, 2.0 or 3.0 |
| 8 | 2 or 4 | length of the label, little-endian. Two bytes in version 1.0, four after that |
| 10 or 12 | length | the label, filled with spaces, ending in a line end |
| after that | shape × size | the values, or a pickle if `descr` contains `O` |

Version 2.0 allows longer labels, and 3.0 allows names in any alphabet. An array with named columns has a list for `descr`, with a name and a type for each. This follows NumPy's NEP 1 and NumPy 2.3.
