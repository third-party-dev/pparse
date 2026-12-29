# An unknown file, start to finish

This chapter follows one unknown file from the first look to a written report: what's in it, how we know, and what's left over.

> **The question.** Someone gives you a file and asks, "What's in it?" Where do you begin, when are you finished, and what do you write down?

## The case

Here it is. It's called `update.bin`, and it's for a machine that sorts fruit on a conveyor belt. The person who sends it to you says that there "might be some AI in it".

It's a made-up file, small enough to see all of it, and it can't run. A real one of this kind has fifty megabytes. The steps are the same.

**Before anything else, write down what you've been given.** You want to be able to prove later that you've looked at this file and not at another one.

```console
$ wc -c update.bin
2840 update.bin
$ sha256sum update.bin
8b67cfd1f8339349ed76ac769dc8a19ea7e9a4d3c82c530a08ba732a6b0663cf  update.bin
```

And from now on we work on a copy.

## First look

```console
$ pparse parse update.bin | cut -c1-96
node @1:0+2840 = 40003([["bits", 64], ["order", "little"], ["type", "EXEC"], ["machine", "AArch6
  array = "segments"
    segment @1:0+512 = 40003([["type", "LOAD"], ["flags", 5], ["address", 4194304], ["physical",
  array = "sections"
$ xxd update.bin | head -2
00000000: 7f45 4c46 0201 0100 0000 0000 0000 0000  .ELF............
00000010: 0200 b700 0100 0000 7800 4000 0000 0000  ........x.@.....
```

It's an ELF file, a program for Linux. The machine is `AArch64`, 64-bit Arm, which fits a small computer at a conveyor belt. The dump agrees: the first four bytes are the signature, `7f 45 4c 46`, and `b7` in the second line is the number for this processor.

So it's a program. We won't start it. Everything we want to know can be had by reading.

There's something else in that tree. The program has a single segment, the part that Linux loads into memory, and it's 512 bytes long. The file has 2,840. An ELF file doesn't have to explain what comes after its last segment, and this one doesn't.

*What does it talk about?* `strings` prints everything that looks like text:

```console
$ strings -n 8 update.bin
sorter 2.1
usage: sorter --camera N
cannot open camera
loading network
belt stopped
pparse tiny
min_runtime_version
serving_default
```

There's a camera, a belt, and a line that says `loading network`. After those comes something else: `min_runtime_version` and `serving_default`. If you've looked into a TFLite file before, you'll recognize them.

This is all still hearsay. Text in a file proves that the text is in the file. Now we'll look for a body.

## Finding what's inside

Every format with a signature can be found inside of something else: you look for the signature everywhere, and not just at the start. This short script does it for a few of them.

```python
# find_signatures.py
import sys

KNOWN = {
    b"TFL3": ("TensorFlow Lite", 4),
    b"GGUF": ("GGUF", 0),
    b"PK\x03\x04": ("ZIP", 0),
    b"\x89HDF": ("HDF5", 0),
    b"\x93NUMPY": ("NumPy", 0),
    b"\x1f\x8b\x08": ("gzip", 0),
    b"\x28\xb5\x2f\xfd": ("Zstandard", 0),
}

data = open(sys.argv[1], "rb").read()
for signature, (name, place) in KNOWN.items():
    at = data.find(signature)
    while at >= 0:
        print("%8d  %s" % (at - place, name))
        at = data.find(signature, at + 1)
```

```console
$ python3 find_signatures.py update.bin
    1024  TensorFlow Lite
    2752  gzip
```

The number after the name in the table is where in a file the signature sits. TFLite has it at byte 4, so the file has to begin four bytes earlier. That's a detail which has cost many people an evening.

A hit isn't a proof either. In a large file, three given bytes turn up by accident every now and then. A thorough script would try to parse each hit, and drop those that fail. We'll do it by hand.

## Taking the model out

If there's a model at 1024, how long is it? FlatBuffers files don't say how long they are. But at 2752 something else begins, so it can't be longer than 1,728 bytes.

You don't have to cut anything out. A unipath can point at a piece of a file, and `#ns+tflite:/` after it says how to read the piece.

```console
$ pparse get 'update.bin#dat+slice:/?offset=1024&length=1728#ns+tflite:/' | sed -n '1,4p'
node @1:1024+1728
  object @1:1052+4
    member = "version"
      int = 3
```

It parses. That's much better evidence than four letters: a random piece of data doesn't have a version number, a list of operators and a set of graphs in all the right places.

yannt is the companion of pparse. It asks what a model says, whatever format it's in. It takes the same path, and so it can go right on:

```console
$ yannt 'update.bin#dat+slice:/?offset=1024&length=1728' --want mlmodel:graph --format table
graph 0 (main): 5 nodes, 4 edges
NODE    OPERATOR          IN       OUT
0/in0   (input)                    cond
0/in1   (input)                    x
0/op0   Add+Relu          x, w*    y
0/op1   If then=1 else=2  cond, y  z
0/out0  (output)          z

graph 1 (then): 3 nodes, 2 edges
NODE    OPERATOR            IN  OUT
1/in0   (input)                 a
1/op0   tflite:custom:MyOp  a   b
1/out0  (output)            b

graph 2 (else): 3 nodes, 2 edges
NODE    OPERATOR            IN  OUT
2/in0   (input)                 a
2/op0   tflite:custom:MyOp  a   b
2/out0  (output)            b

* stored in the file
```

What does this tell us?

- It's a very small network, with two inputs, `cond` and `x`, and one output.
- It has a branch: depending on `cond`, one of two graphs runs.
- Both of these have an operator `MyOp` that TFLite doesn't know. The code for it must be somewhere else, most likely in the program around it.

The last one goes on the list of open questions.

```console
$ yannt 'update.bin#dat+slice:/?offset=1024&length=1728' --want mlmodel:fingerprints --format table | grep "^("
(values)        -       01e113b8666522c6fed84c6d1c22853b72cfc4cfc1d667664bebc443f274aba0
(architecture)  -       d5bcc3a6a993831aea95e9d15c481aa0edd438f6efd43fd395b363d2eab106a8
(shapes)        -       33b86a8f6ee50a5e69417ccad38d3e437900af3ebeb68b3b2d3c81f38ee7fa44
```

With these three numbers you can search a collection of known models. If `(values)` turns up in it, you know where the model is from. In this case it does: it's a test file that comes with pparse.

## And the rest

At 2752 there's gzip. What's in it?

```console
$ pparse get 'update.bin#dat+slice:/?offset=2752&length=88#dat+gzip:/' --bytes
{"labels": ["ripe", "unripe"], "report_to": "http://updates.example/belt"}
```

It's the settings: the names of the two classes, and an address. The model decides between ripe and unripe. And something is reported to somewhere.

This is the most interesting line in the whole file, and it isn't in the model at all. If we'd stopped as soon as we'd found the model, we would have missed it.

## Where are the 75 cents?

In August 1986 the computers of a laboratory in Berkeley were 75 cents off. Two programs kept track of who'd used how much computer time, and they didn't agree. It would've been easy to round it off. Instead Cliff Stoll, an astronomer who'd just been moved to the computer center, looked for the 75 cents, and found a user who shouldn't have been there. Months later that led to a group in Germany that broke into military computers and sold what they found to the KGB.

Most small discrepancies are just that. But nobody knows which kind it is until someone has followed it to the end.

We've looked at three pieces. Now we'll count. Every byte of the file has to belong to something.

| From | To | Bytes | What it is | How we know |
| ---: | ---: | ---: | --- | --- |
| 0 | 215 | 216 | ELF header, program | signature, fields |
| 216 | 1,023 | 808 | zeros | looked |
| 1,024 | 2,739 | 1,716 | TFLite model | parsed |
| 2,740 | 2,751 | 12 | zeros | looked |
| 2,752 | 2,839 | 88 | gzip: settings | unpacked |
| | | **2,840** | | the size of the file |

"Looked" is something that you have to really do. Two lines of Python are enough:

```console
$ python3 -c "d = open('update.bin', 'rb').read(); print(any(d[216:1024]), any(d[2740:2752]))"
False False
```

No byte in the gaps is anything but zero. The bill adds up.

> **Rule.** You're finished when you can say for every byte what it is, or that you don't know.

With a real file the second half of that sentence matters. There'll be a piece that you can't explain. Then put a line in the table: "bytes 40,960 to 53,247, unknown, look random". That's an honest result, and the next person will know where to go on.

## Writing it down

What's in your head now is worth nothing tomorrow. This is a finding that somebody can use:

> **File.** `update.bin`, 2,840 bytes, with the SHA-256 from above.
>
> **Finding.** The file is a program for 64-bit Arm Linux. It contains a TensorFlow Lite model of 1,716 bytes at offset 1,024, and compressed settings of 88 bytes at offset 2,752.
>
> **Model.** Two inputs, one output and one branch. It uses an operator, `MyOp`, that isn't part of TensorFlow Lite. The weights are identical to those of a published test file.
>
> **Settings.** Two classes, `ripe` and `unripe`, and a network address, `http://updates.example/belt`, under the name `report_to`.
>
> **Not examined.** The program's own instructions. What `MyOp` does, and whether and what the program sends to that address, isn't known.
>
> **How.** pparse and yannt, with the commands attached. Nothing was executed.

Look at how it's worded. It says that there's an address, called `report_to`. It doesn't say that the program sends data there, because we haven't seen that. It might be a leftover from a test. Whoever reads it can decide if that has to be found out.

## Summary

Write down what you got. Look at the first bytes and at the text. Search for signatures everywhere, and confirm every hit by parsing it. Point at the pieces with unipaths, and there's no need to cut the file up. Look at the rest as carefully as at the model, and add up all the bytes. In the report, keep what you saw apart from what you suppose, and say what you didn't look at.

And if one of the pieces is a model in a format that nobody has described yet? That's when it gets really interesting.

## Try it

1. Why is searching for `1f 8b` alone a bad idea in a file of 50 MB? *(Two given bytes turn up by accident once in every 65,536 places. You'd have hundreds of false hits. The third byte, `08`, helps a lot.)*
2. A signature scan finds nothing, but `strings` shows names like `conv1.weight`. What do you try? *(A format without a signature, such as Safetensors, protobuf or MessagePack. Look at what comes just before the first name. It's often a length.)*
3. What would you do if the last piece was 88 bytes that look random? *(Try the usual ways of unpacking. If none works, note offset, length and "unknown", and that it could be compressed, encrypted or a signature.)*
