# Safetensors

By 2022 the world of open models had an awkward habit. People downloaded files from strangers, thousands of times a day, in a format
that could run programs. Everyone knew. The chapter on loading showed how it works: a pickle is a list of instructions, and one of them is "call this". It went on anyway,
because the alternatives were each missing something, and because nearly everybody is nice.

Hugging Face, whose site most of those files were on, decided to make a format so dull that nothing could hide in it. No objects, no code, no
cleverness. Just numbers, and a list of where they are. It's called Safetensors, and being dull turned out to be its best feature.

Picture a moving truck with everything you own in it. Taped inside the door is an inventory: each
item, its size, and how many feet back from the front of the cargo space it sits. Behind that, the
boxes are packed wall to wall with no gaps. If all you want is the lamp, you read one sheet of paper
and walk straight to it.

A Safetensors file is packed like that truck. You'll meet it whenever you download a model from the hub, usually as
`model.safetensors`. It's the best format to open first, because the whole idea fits in fewer than a
hundred bytes.

> **The question.** You have a Safetensors file and no library that can read it. How do you find one tensor in
> it? Which bytes do you read first, and how do they tell you where to go next?

## A whole file, all 88 bytes

This file holds one tensor, called `w`, with two rows and two columns:

```console
$ xxd -g1 tiny.safetensors
00000000: 40 00 00 00 00 00 00 00 7b 22 77 22 3a 7b 22 64  @.......{"w":{"d
00000010: 74 79 70 65 22 3a 22 46 33 32 22 2c 22 73 68 61  type":"F32","sha
00000020: 70 65 22 3a 5b 32 2c 32 5d 2c 22 64 61 74 61 5f  pe":[2,2],"data_
00000030: 6f 66 66 73 65 74 73 22 3a 5b 30 2c 31 36 5d 7d  offsets":[0,16]}
00000040: 7d 20 20 20 20 20 20 20 00 00 80 3f 00 00 00 40  }       ...?...@
00000050: 00 00 40 40 00 00 80 40                          ..@@...@
```

As before, the offsets are on the left, the bytes in the middle and the same bytes as text on the right.
That last column already gives most of the file away. There's readable text in the middle, and
something unreadable on either side of it.

## Finding the tensor by hand

Here is the same file with its parts marked. They come in the order in which a reader needs them.

```hexdump 0-7=length 8-64=description 65-71=filler 72-87=values
00000000: 40 00 00 00 00 00 00 00 7b 22 77 22 3a 7b 22 64  @.......{"w":{"d
00000010: 74 79 70 65 22 3a 22 46 33 32 22 2c 22 73 68 61  type":"F32","sha
00000020: 70 65 22 3a 5b 32 2c 32 5d 2c 22 64 61 74 61 5f  pe":[2,2],"data_
00000030: 6f 66 66 73 65 74 73 22 3a 5b 30 2c 31 36 5d 7d  offsets":[0,16]}
00000040: 7d 20 20 20 20 20 20 20 00 00 80 3f 00 00 00 40  }       ...?...@
00000050: 00 00 40 40 00 00 80 40                          ..@@...@
```

### Stop 1: how long is the description?

The first eight bytes are a single number, little-endian. Written the way people write numbers, `40 00 00 00 00 00 00 00` is therefore
hexadecimal 40 with a lot of zeros in front, which is 64. So the next 64 bytes describe what's in
the file.

### Stop 2: the description

Those 64 bytes, called the **header**, are ordinary JSON:

```json
{"w": {"dtype": "F32", "shape": [2, 2], "data_offsets": [0, 16]}}
```

There's one entry for each tensor. This one says that `w` holds 32-bit floating-point numbers
(`F32`) in two rows of two, and that its values run from 0 up to, but not including, 16.

*From 0, counted from where?* It can't be the start of the file, because that is where the length
was. The offsets count from the end of the header, just as the inventory in the truck measures from
the front of the cargo space and not from the bumper. You have to add the distance yourself:

| Step | Bytes |
| --- | ---: |
| The length itself | 8 |
| The header it announces | + 64 |
| Where `w` begins, from its entry | + 0 |
| **Where `w` is in the file** | **72, or hex 48** |

### Stop 3: the values

At hex 48 the dump says `00 00 80 3f`. That is how a 32-bit float stores 1.0, again with its
smallest part first. The next three groups of four bytes are 2.0, 3.0 and 4.0. Those are the four
values of `w`, and the file ends there.

*What about the seven bytes in between?* The JSON closes with the brace at hex 40, and the seven
bytes after it are all `20`, the code for a space. They are filler: the program that wrote the file
adds spaces until the length of the header is a multiple of eight, so that the values begin at a
round address. The spaces count as part of the header, which is why the length said 64 and not 57.

## The same walk in Python

Two reads and one jump are all it takes:

```python
# read_tensor.py
import json
import struct

with open("tiny.safetensors", "rb") as f:
    length = struct.unpack("<Q", f.read(8))[0]
    header = json.loads(f.read(length))
    tensor = header["w"]
    begin, end = tensor["data_offsets"]
    f.seek(8 + length + begin)
    values = struct.unpack("<4f", f.read(end - begin))

print(tensor["shape"], values)
```

```console
$ python3 read_tensor.py
[2, 2] (1.0, 2.0, 3.0, 4.0)
```

In the `struct` patterns, `<` means little-endian, `Q` an eight-byte whole number, and `f` a 32-bit
float.

That's a complete reader in a dozen lines, and you could write it again tomorrow without looking. Not many formats can say that.

It's fine for a file you made yourself. It believes everything the file says, though, and that is
the subject of a later section.

## The map

<figure>

![A Safetensors file drawn as a strip: an eight-byte length, the JSON header, a little filler, then the tensor data with every tensor right behind the one before](../../diagrams/pparse/formats/safetensors.svg)

<figcaption>The regions of a Safetensors file. Widths are not to scale.</figcaption>
</figure>

The drawing isn't to scale, and in a real file the proportions are lopsided. In a YOLOv5 object
detector converted to Safetensors, the header describes 427 tensors in 40,256 bytes. The values
behind it take 36,698,132 bytes. For every byte of description there are more than nine hundred
bytes of numbers.

That's why the layout works so well. The small part tells you everything about the large part, and
it comes first. You can list every tensor in the file without reading a single weight.

## Why is it like this?

What pickle offers is flexibility: any object, of any kind, comes back as it was. Safetensors gives that up on purpose. The header can name tensors and say where they
are, and it has no way to say "now call this". It can't describe the model's structure either:
nothing in the file says that `w` feeds into another layer. That knowledge has to come from
somewhere else, usually a `config.json` beside the file and the code of the model.

That was a bet that people would accept less in exchange for not having to worry. They did. It took one more step, though, because a format isn't safe just because its name says so.

> **Story. Hiring the burglars.** In March 2023 Hugging Face, EleutherAI and Stability AI paid the security firm Trail of Bits to attack the format and its library.
> They found nothing that would run code. They did find that a crafted file could be read as *two different models*, depending on who was
> reading: the rules left room for interpretation. The rules were tightened, the report was published that May, and Safetensors became the default. The strictness
> you'll see in the next section is what's left of that finding.

## What a file can claim

Nothing in the file can run. That's not the same as saying that everything in it is so. The inventory was written by whoever packed the truck, and nothing forces it to be true.

Take the length. It has eight bytes, so it can announce more than eighteen billion billion bytes of
header, in a file of 88 bytes. A reader that reserves the memory first and checks later has already
lost. The reference library refuses any header above 100,000,000 bytes, and so does pparse.

The entries can be wrong as well. In this file the shape was changed to two rows of three, which
needs 24 bytes, while the offsets still set aside 16:

```console
$ pparse get 'wrong-shape.safetensors#ns+safetensors:/w'
tensor @1:72+16 = 40003([["name", "w"], ["dtype", "F32"], ["shape", [2, 3]], ["data_offsets", [0, 16]], ["nbytes", 24], ["error", "shape and dtype imply a different length than data_offsets"]])
```

Two statements about the same tensor disagree, and nothing in the file says which one is right. So
pparse reports both and leaves the decision to you.

Two tensors can also claim the same bytes, and a file can carry something after the last tensor:

```console
$ pparse parse overlap.safetensors | head -2
node @1:0+136 = 40003([["header_length", 112], ["data_offset", 120], ["tensor_count", 2]])
  ! malformed: tensor data offsets overlap
$ pparse parse extra.safetensors | head -2
node @1:0+88 = 40003([["header_length", 64], ["data_offset", 72], ["tensor_count", 1]])
  ! malformed: bytes after the last tensor
$ tail -c +89 extra.safetensors
hello, reader
```

The format forbids both, because the tensors have to fill the space exactly. That strictness is
useful to anyone who inspects files. Anything tucked between the tensors or behind them shows up at
once.

> **Rule.** Everything a file says about itself is a claim. Check it against the bytes that are really there before acting on it.

## What pparse makes of it

You've now done by hand what a parser does, including the suspicious parts. Give pparse the toy, and it takes the walk from earlier in this chapter:

```console
$ pparse parse tiny.safetensors
node @1:0+88 = 40003([["header_length", 64], ["data_offset", 72], ["tensor_count", 1]])
  object @1:8+57
    member @1:9+55 = "w"
...
  tensor @1:72+16 = 40003([["name", "w"], ["dtype", "F32"], ["shape", [2, 2]], ["data_offsets", [0, 16]], ["nbytes", 16]])
```

Each line is one thing that was found, and the indentation shows what is inside what. After the `@`
comes its place in the file: `1:72+16` means file 1, offset 72, 16 bytes long. The arithmetic from
Stop 2 is already done. `40003([...])` is only the notation for a list of names and values that
keeps its order.

To get one tensor, put its name after the name of the file. With `--bytes` you get its values as
they are stored:

```console
$ pparse get 'tiny.safetensors#ns+safetensors:/w' --bytes | xxd -g1
00000000: 00 00 80 3f 00 00 00 40 00 00 40 40 00 00 80 40  ...?...@..@@...@
```

Those are the last sixteen bytes of the first dump in this chapter.

### On a real file

The YOLOv5 file is about 36.7 MB. `--stats` tells how much of it was read to list everything inside:

```console
$ pparse parse yolov5su.safetensors --stats 2>&1 | grep -c '^  tensor'
427
$ pparse parse yolov5su.safetensors --stats 2>&1 | grep -o 'bytes_read=[0-9]*'
bytes_read=65536
```

All 427 tensors were listed after reading 65,536 bytes, less than a fifth of one percent of the
file. The rest was never touched, and that would still be so if every tensor were a thousand times
larger.

### On a damaged file

`cut.safetensors` is the toy with its last twelve bytes missing, as if a download had stopped:

```console
$ pparse parse cut.safetensors | head -2
node @1:0+76 = 40003([["header_length", 64], ["data_offset", 72], ["tensor_count", 1]])
  ! truncated: tensor data extends past the end of the file
$ pparse get 'cut.safetensors#ns+safetensors:/w' --bytes | xxd -g1
pparse: only 4 of 16 bytes are there
00000000: 00 00 80 3f                                      ...?
```

The description is whole, so you still learn what was in the file. Of the values, you get the one
that survived, along with a plain statement of how much is missing.

There's a limit to this. If the cut falls inside the header, the inventory itself is torn, and
pparse stops:

```console
$ pparse parse cut-early.safetensors
node @1:0+40 [failed]
  ! truncated: the header is longer than the node
```

Since the header is at the very front, a download that got past the first moments will nearly always
include it.

## Models in several files

Large models are often split into several Safetensors files, called **shards**, with a small JSON
file that says which shard has which tensor:

```console
$ python3 -m json.tool model.safetensors.index.json
{
    "metadata": {
        "total_size": 16
    },
    "weight_map": {
        "a": "model-00001-of-00002.safetensors",
        "b": "model-00002-of-00002.safetensors"
    }
}
```

Each shard is a complete Safetensors file with its own length and header, so everything above still
holds. Ask for a tensor through the index, and pparse goes to the right shard:

```console
$ pparse get 'model.safetensors.index.json#ns+safetensors-index:/b' --bytes | xxd -g1
00000000: 00 00 40 40 00 00 80 40                          ..@@...@
```

The index doesn't give shapes or offsets. For those, the shard has to be there.

## Summary

To find a tensor, read eight bytes, and they tell you how long the description is. Read the
description, and it tells you the type, the shape and the place of every tensor. Add 8 and the
length of the header to that place, and you have the address in the file.

Nothing in that walk runs code, and it costs the same however large the weights are. What the file
says about itself is still only a claim, so check it against the size of the file.

A dull format is a fine thing for sharing weights. But when somebody wants to *run* a model from a single file, on a laptop, with nothing
else installed, dull isn't enough. That file needs to know its own vocabulary, and a good deal more. The next format started as one person's weekend project of that kind.

## Try it

1. In the dump of `tiny.safetensors`, find the four bytes of the value in the second row and first column. *(They start at hex 50.)*
2. In the YOLOv5 file, the header length is 40,256, and `model.0.conv.weight` has the offsets 516 and 14,340. Where in the file does it start?
   Its shape is 32 × 3 × 6 × 6 in `F32`: do the offsets agree with that? *(It starts at 40,780. They do: 13,824 bytes.)*
3. Change the first byte of a copy of `tiny.safetensors` from `40` to `41`. The header then takes in one byte of the values.
   Predict where `w` will be said to start, and what will be wrong at the end of the file, then ask pparse.
   *(It moves to 73, and the last value is one byte short.)*

## Reference

### Layout

Offsets are from the start of the file. *N* is the header length.

| Offset | Size | What it is |
| --- | --- | --- |
| 0 | 8 | *N*, unsigned, little-endian. At most 100,000,000 |
| 8 | *N* | Header: UTF-8 JSON, padded with spaces by the usual writers |
| 8 + *N* | to the end | Values, little-endian, last dimension varies fastest, no gaps |

### Header

| Key | Value |
| --- | --- |
| *a tensor's name* | An object with the three fields below. No name may appear twice |
| `dtype` | One of the types below, in capitals |
| `shape` | List of whole numbers. `[]` is a single value; a 0 anywhere means no values |
| `data_offsets` | `[begin, end]`, counted from 8 + *N*. `end` isn't included |
| `__metadata__` | Optional. Names and values, all of them text. Not a tensor |

### Types

| Bits per value | Types |
| ---: | --- |
| 4 | `F4` |
| 6 | `F6_E2M3`, `F6_E3M2` |
| 8 | `BOOL`, `U8`, `I8`, `F8_E4M3`, `F8_E5M2`, `F8_E8M0`, `F8_E4M3FNUZ`, `F8_E5M2FNUZ` |
| 16 | `I16`, `U16`, `F16`, `BF16` |
| 32 | `I32`, `U32`, `F32` |
| 64 | `I64`, `U64`, `F64`, `C64` |

### Recognizing one

There's no signature. A small number in the first eight bytes followed by `{` at offset 8 is a
strong hint, and the header confirms it. The format has no version number either: types have been
added over time, so an old library may refuse a new file.

This section follows the [format description](https://github.com/safetensors/safetensors#format) and
version 0.8.0 of the reference library, read in December 2026.