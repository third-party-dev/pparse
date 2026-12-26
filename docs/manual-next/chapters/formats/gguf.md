# GGUF

On a Friday evening in March 2023, the programmer Georgi Gerganov put some code online. It ran a large language model on a MacBook, with no graphics card and nothing to install. "This was hacked in an evening," said the page. "I have no idea if it works correctly."

It worked. Within days people were running it on phones and on a Raspberry Pi, very slowly and with great joy. The project was called llama.cpp, and it grew faster than anyone could plan for.

Its file format hadn't been planned for that either. The first one began with a fixed list of settings: seven numbers in a row, without names. Whenever a new kind of model needed an eighth, every existing file became unreadable, and everyone converted everything again.
After several rounds of that, in August 2023, the format was replaced by one that was meant to last. That's GGUF.

> **The question.** A single file has to hold a model, its vocabulary and all its settings, and still be readable when next year's models need settings nobody has thought of. How do you lay that out?

## Labels on the boxes

The mistake in the old format is one that anyone can make. Think of a kitchen drawer with seven jars and no labels, where you know that the third one is salt. That works until somebody adds a jar at the front.

GGUF puts a label on every jar. It says what's in it, and also what *kind* of thing that is, so you can move past a jar even if you've never heard of its contents.

The rest of the plan you know from Safetensors: a list first, then the numbers.

## A whole file, all 184 bytes

This toy has two settings and one tensor:

```console
$ xxd -g1 tiny.gguf
00000000: 47 47 55 46 03 00 00 00 01 00 00 00 00 00 00 00  GGUF............
00000010: 02 00 00 00 00 00 00 00 14 00 00 00 00 00 00 00  ................
00000020: 67 65 6e 65 72 61 6c 2e 61 72 63 68 69 74 65 63  general.architec
00000030: 74 75 72 65 08 00 00 00 03 00 00 00 00 00 00 00  ture............
00000040: 74 6f 79 0a 00 00 00 00 00 00 00 74 6f 79 2e 6c  toy........toy.l
00000050: 61 79 65 72 73 04 00 00 00 01 00 00 00 01 00 00  ayers...........
00000060: 00 00 00 00 00 77 02 00 00 00 03 00 00 00 00 00  .....w..........
00000070: 00 00 02 00 00 00 00 00 00 00 00 00 00 00 00 00  ................
00000080: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00  ................
00000090: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00  ................
000000a0: 00 00 80 3f 00 00 00 40 00 00 40 40 00 00 80 40  ...?...@..@@...@
000000b0: 00 00 a0 40 00 00 c0 40                          ...@...@
```

Quite a bit of it is readable: the signature `GGUF`, then `general.architecture` and `toy`, then `toy.layers`. At the end there's the familiar rhythm of small floats.

## Reading it in order

You can't jump to the tensor here. In Safetensors, one number told you the length of the whole description. In GGUF there's no such number, so you walk from label to label until you've seen them all.

<!-- $ xxd -g1 tiny.gguf -->
```hexdump 0-23=header 24-66=setting_1 67-92=setting_2 93-133=tensor_list 134-159=filler 160-183=values
00000000: 47 47 55 46 03 00 00 00 01 00 00 00 00 00 00 00  GGUF............
00000010: 02 00 00 00 00 00 00 00 14 00 00 00 00 00 00 00  ................
00000020: 67 65 6e 65 72 61 6c 2e 61 72 63 68 69 74 65 63  general.architec
00000030: 74 75 72 65 08 00 00 00 03 00 00 00 00 00 00 00  ture............
00000040: 74 6f 79 0a 00 00 00 00 00 00 00 74 6f 79 2e 6c  toy........toy.l
00000050: 61 79 65 72 73 04 00 00 00 01 00 00 00 01 00 00  ayers...........
00000060: 00 00 00 00 00 77 02 00 00 00 03 00 00 00 00 00  .....w..........
00000070: 00 00 02 00 00 00 00 00 00 00 00 00 00 00 00 00  ................
00000080: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00  ................
00000090: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00  ................
000000a0: 00 00 80 3f 00 00 00 40 00 00 40 40 00 00 80 40  ...?...@..@@...@
000000b0: 00 00 a0 40 00 00 c0 40                          ...@...@
```

### Stop 1: the header

After the four letters come three numbers. `03 00 00 00` is the version, 3. The next eight bytes say how many tensors there are: 1. And the eight after that, how many settings: 2.

### Stop 2: a setting

Every text in a GGUF file is written the same way, with its length first. At hex 18 is an eight-byte 20, and then twenty letters: `general.architecture`.

Then comes the kind, `08 00 00 00`. Kind 8 is a text, so another length follows, 3, and `toy`.

The second setting is shorter. `toy.layers`, kind 4, and four bytes with the value 1. Kind 4 is a 32-bit whole number.

There are thirteen kinds in all, including lists. *What's a program to do with a setting it doesn't know?* Read the kind, work out the length, and step over it. That's the entire cure for the trouble with the unlabeled jars.

### Stop 3: the tensor list

At hex 5d the list begins. The name is `w`. It has 2 dimensions, which are 3 and 2. The type is 0, for `F32`, and the offset is 0.

*3 and 2?* This tensor has two rows of three. GGUF counts dimensions from the inside out, starting with the one where neighbors sit side by side. PyTorch and NumPy count the other way and would say [2, 3]. The bytes are the same.

### Stop 4: the values

The offset counts from the start of the data, and the data begins at the next multiple of 32. The list ended at 134, so 26 zeros are filled in, and `w` starts at 160.

There are your six floats, 1.0 to 6.0.

## The map

<figure>

![A GGUF file as a strip: signature, header, settings, tensor list, padding, tensor data](../../diagrams/pparse/formats/gguf.svg)

<figcaption>The regions of a GGUF file, with a setting and a tensor entry enlarged.</figcaption>
</figure>

In the little storyteller from Part 1, the settings and the list take 14,176 bytes and the weights 1.17 million. The larger part of those 14,176 bytes is the vocabulary: 512 pieces of words, each with a score.

## Why not simply Safetensors?

It's a fair question, since the two look so similar. The difference is who's going to read the file.

A Safetensors file is read by a program that already has the model's code and its configuration beside it. A GGUF file is read by one program on somebody's laptop, and it's the only thing that person downloaded. So everything that program needs has to be inside. How many layers? How long can the text be? Which pieces of words does it know?

The *method* is still missing, as you saw earlier. `general.architecture` names it and leaves the rest to llama.cpp.

The gaps between tensors are for the laptop, too. The program maps the file into memory and works with the weights where they are. For that, they have to start at round addresses. Safetensors packs its boxes wall to wall, and GGUF leaves room to get a hand in.

## Numbers in blocks

Here's the one hard part. The kinds of tensor include some you've never seen in Python: `Q4_0`, `Q5_1`, `Q6_K` and thirty or so more. They are the reason that large models fit on laptops at all.

The simplest is `Q4_0`. It takes 32 weights at a time and stores one shared scale for them, a 16-bit float. Each weight then becomes a whole number from 0 to 15, which takes four bits. Two of those fit in a byte.

| 32 weights as | Bytes |
| --- | ---: |
| `F32` | 128 |
| `F16` | 64 |
| `Q4_0`: a scale and 32 half bytes | 18 |

So the size of a tensor can no longer be had by multiplying its shape by the size of a number, because there's no "size of a number". You divide by 32 and multiply by 18. A tensor whose rows can't be divided by 32 can't be stored that way.

What's lost in the rounding, and how to get floats back, is a subject of its own.

## What goes wrong

**The file can promise too much.** The counts in the header are only claims. This one says that it has a million tensors:

```console
$ pparse parse greedy.gguf | grep '!'
  ! malformed: a tensor's name is longer than 65535 bytes
```

A careless reader would reserve room for a million entries first. That sort of mistake in the reading of GGUF files has led to real security holes, and to fixes. pparse believes nothing in advance. It read the first tensor, went on to the second, and found itself in the filler and the weights, where the length of the name made no sense.

**The alignment is a setting.** It's 32 unless `general.alignment` says otherwise. A reader that assumes 32 works on nearly every file, and silently reads garbage from the rest.

**The byte order isn't announced.** There are big-endian GGUF files for some large IBM machines. Nothing says so directly. But the version is a small number, so if it reads as 50,331,648, you're holding it the wrong way around. That number is 3 with its bytes reversed:

```console
$ xxd -g1 -l 8 stories260K-be.gguf
00000000: 47 47 55 46 00 00 00 03                          GGUF....
$ pparse parse stories260K-be.gguf | head -1 | cut -c1-90
node @1:0+1185376 = 40003([["version", 3], ["byte_order", "big"], ["tensor_count", 48], ["
```

> **Rule.** When a number makes no sense, try it backwards before you call the file broken.

## What pparse makes of it

```console
$ pparse parse tiny.gguf
node @1:0+184 = 40003([["version", 3], ["byte_order", "little"], ["tensor_count", 1], ["metadata_count", 2], ["alignment", 32], ["data_offset", 160]])
  array = "metadata"
    metadata @1:64+3 = 40003([["name", "general.architecture"], ["type", "string"], ["value", "toy"]])
    metadata @1:89+4 = 40003([["name", "toy.layers"], ["type", "u32"], ["value", 1]])
  tensor @1:160+24 = 40003([["name", "w"], ["dtype", "F32"], ["ggml_type", 0], ["dims", [3, 2]], ["shape", [2, 3]], ["offset", 0], ["nbytes", 24]])
```

You get the shape in both directions, `dims` as in the file and `shape` the way Python counts. The list of settings is in the tree, and each has a name to ask for:

```console
$ pparse get 'tiny.gguf#ns+gguf:/toy.layers'
metadata @1:89+4 = 40003([["name", "toy.layers"], ["type", "u32"], ["value", 1]])
$ pparse get 'tiny.gguf#ns+gguf:/w' --bytes | xxd -g4 -e
00000000: 3f800000 40000000 40400000 40800000  ...?...@..@@...@
00000010: 40a00000 40c00000                    ...@...@
```

A long vocabulary is only read when somebody wants it, which is good news with models that know 200,000 pieces of words.

Large models are often split, with names like `model-00001-of-00003.gguf`. Name any part, and pparse looks in the others as well:

```console
$ pparse parse split-00001-of-00003.gguf | grep -c '^  tensor'
0
$ pparse parse split-00002-of-00003.gguf | grep -o '"name", "[a-z.0-9]*"'
"name", "split.no"
"name", "split.count"
"name", "split.tensors.count"
"name", "a"
"name", "b"
$ pparse get 'split-00001-of-00003.gguf#ns+gguf:/a' | cut -c1-60
tensor @2:192+16 = 40003([["name", "a"], ["dtype", "F32"], [
```

## Summary

GGUF is a header with two counts, a list of labeled settings, a list of tensors and then the tensors, each at a round address. Because every setting says what kind it is, a reader can step over the ones it doesn't know, and that is what makes the format last. The settings include the vocabulary, so one file is enough to run the model, for a program that knows the architecture.

This format came out of a crisis. The next was designed in a quiet week by one person who thought hard about who'd be reading it in thirty years.

## Try it

1. In `tiny.gguf`, change the byte at hex 59 from `01` to `02`. What did you change? *(The number of layers.)*
2. A tensor has dims 4096 and 32000 and the type `Q4_0`. How many bytes is it? *(4096 × 32000 / 32 × 18 = 73,728,000.)*
3. Why can't you list the tensors of a GGUF file by reading its first 24 bytes and one jump? *(The settings before the list have no total length.)*

## Reference

### Layout

All numbers are little-endian, except in big-endian files, where everything is reversed. A *text* is an eight-byte length and that many bytes.

| Part | Contents |
| --- | --- |
| Header, 24 bytes | `GGUF`, version (4 bytes), number of tensors (8), number of settings (8) |
| Each setting | name (text), kind (4), value |
| Each tensor | name (text), number of dimensions (4), dimensions (8 each), type (4), offset (8) |
| Filler | zeros up to a multiple of the alignment |
| Data | tensors in the order of the list, each filled up to the alignment |

Version 1 used four bytes where versions 2 and 3 use eight for counts and lengths.

### Kinds of setting

| Kind | Is | Kind | Is |
| --- | --- | --- | --- |
| 0, 1 | `U8`, `I8` | 7 | yes or no, one byte |
| 2, 3 | `U16`, `I16` | 8 | text |
| 4, 5 | `U32`, `I32` | 9 | list: kind (4), count (8), elements |
| 6 | `F32` | 10, 11, 12 | `U64`, `I64`, `F64` |

### Recognizing one

The first four bytes are `47 47 55 46`, in big-endian files too. The next four are the version, 1 to 3. This section follows ggml's `gguf.md` and source, read in December 2026.
