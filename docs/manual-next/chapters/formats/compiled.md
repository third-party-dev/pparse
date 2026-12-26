# TensorRT, OM and RKNN

You can buy a suit off the rack. It fits many people more or less, and you can pass it on to your brother. Or you can go to a tailor. The tailor measures you, cuts the cloth, and makes something that fits you better than anything you've ever worn. It won't fit your brother at all.

All the formats so far were off the rack. A Safetensors file runs on any computer. That has a price: before the model can run, some program has to work out how to do it well on *this* machine. Which operations can be merged? What goes into memory first?

A chip maker's tool does that work once, in advance, and stores the result. The result is fast. It only runs on that one kind of chip, though, and sometimes only with that one version of the driver.

> **The question.** What's left of a model once it's been tailored for a chip? And what can you still learn from the file?

## What gets lost

When a model is compiled, three things happen to what we know:

**The layers disappear.** A convolution, its bias and its activation become one step. The step has no name that you'd recognize, or one that's been glued together.

**The weights change.** They're rounded, reordered, split into blocks, and laid out just as the chip wants them. They aren't a matrix with rows and columns anymore.

**Machine code appears.** And with it, a new question. This file isn't only data. Something in it will be *executed*.

And one more thing is missing: the documentation. Chip makers seldom say what these files look like. What's in this chapter comes from their public tools, from a few header files, and from people who compared many files until a pattern showed. Where nobody knows, it says so.

## TensorRT

**TensorRT** is NVIDIA's tool. The files are called `.engine`, `.plan` or `.trt`, and start with `ftrt`.

<figure>

![A TensorRT engine: header, list of sections, engine, weights and an end mark](../../diagrams/pparse/formats/tensorrt.svg)

<figcaption>TensorRT: the frame is understood. The largest block in it is not.</figcaption>
</figure>

There's a header of 32 bytes, with the total size and the version of TensorRT that made it. Then there's a list of sections, each with a tag of four letters, an offset and a length. You've known how to read that since Safetensors.

The tags look like nonsense: `NGNE`, `THGW`, `NAEL`. Read them backwards. ENGN, WGHT, LEAN: the engine, the weights, and "lean". Somebody put four letters into a 32-bit number, and the small end came first. It's the same thing that turned CNTK's name around.

The end mark is related to the signature, but you can't see it right away. The last four bytes are `99 8b 8d 8b`. Take `ftrt`, which is `66 74 72 74`, and turn over every bit. It's the signature, as a negative.

Of the ten published engines that were compared for this, two had a surprise in the `NAEL` section: a complete Windows library of 44 MB. It's a small TensorRT, packed along so that the engine also runs with other versions. So the file with a "model" in it can contain a program that the computer loads.

What the block `NGNE` says inside is unknown. There's a header with a size, and you can check that. The rest is NVIDIA's business.

> **Rule.** "We know where it starts and ends, and not what it means" is a proper result. Write it down like that.

## Huawei OM

**OM** files, "offline models", are for Huawei's Ascend chips. They start with `IMOD`, which you now read without effort.

<figure>

![A Huawei OM file: a header, a table of partitions, model, weights, tasks and kernels](../../diagrams/pparse/formats/om.svg)

<figcaption>OM: a disk with partitions, on a small scale.</figcaption>
</figure>

It's by far the friendliest of the three. After a header of 256 bytes, there's a table with **partitions**, like on a hard disk. Each has a kind, a start and a size:

| Kind | Contents | Can you read it? |
| ---: | --- | --- |
| 0 | the model: operations, names, shapes | yes, it's protobuf |
| 1 | the weights | as bytes |
| 2 | the tasks: what the chip does, in which order | yes, protobuf |
| 3 | the kernels: machine code | the frame, yes: each is an ELF file |

So the names of the operations are there, and how they're connected. You can still see quite well what the model was.

There's a trap in the table. In older files its numbers have four bytes, and in newer ones eight, and the header doesn't say which. How do you find out? You try both. Only one of them gives partitions that lie next to each other without gaps, and end exactly at the end of the file. It's the same argument as with MessagePack: the right answer is the one that adds up.

## RKNN

**RKNN** is for the chips by Rockchip that are in many small computers and cameras. This is a small one:

```console
$ xxd -g1 -l 96 tiny.rknn
00000000: 52 4b 4e 4e 00 00 00 00 06 00 00 00 00 00 00 00  RKNN............
00000010: 2c 02 00 00 00 00 00 00 00 00 00 00 00 00 00 00  ,...............
00000020: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00  ................
00000030: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00  ................
00000040: 38 00 00 00 52 4b 4e 4e 00 00 2e 00 18 00 04 00  8...RKNN........
00000050: 08 00 0c 00 00 00 00 00 00 00 00 00 10 00 00 00  ................
```

At the front is `RKNN`. At 8 there's a version, 6, and at 16 the size of what follows. At 64 a FlatBuffers file begins, and it's signed once more with `RKNN` in the usual place.

And behind that comes something friendly:

```console
$ strings -n 20 tiny.rknn
{"version":"example","nodes":[{"op":"RKNN_OP_NNBG"}]}
```

It's JSON. In this toy there's only one line, and it lists a single operation. In a real file it describes the inputs and the outputs, and says which chip it's for.

<figure>

![An RKNN file: header, a FlatBuffers payload, and JSON at the end](../../diagrams/pparse/formats/rknn.svg)

<figcaption>RKNN: a header, a model for the chip, and a text for people.</figcaption>
</figure>

Older versions have the weights in the middle without any description. And there are files that are encrypted, starting with `CYPTRKNN`. There you can say that it's encrypted, and that's all.

## What you can still find out

Even from an engine that keeps its secrets, you can learn a good deal:

- **Which tool made it, and in what version.** That's nearly always at the front.
- **What it's for.** The chip's name or number.
- **What goes in and what comes out.** The program that uses the model has to know, so it's rarely hidden.
- **How large the weights are.** Divide by the size of a number, and you know roughly how many there were.
- **Texts.** The names of the original layers often survive in some corner, and `strings` finds them.
- **What's *in* it.** An ELF or a DLL in a model file is a fact that you should report.

## Summary

A compiled model has steps instead of layers, reordered numbers instead of matrices, and machine code. You can often read the frame: a header, a list of parts, their sizes. In OM and RKNN, a good part of the description survives. In TensorRT, the core stays closed. But where it came from, what it's for and what's inside can nearly always be said.

Inside these files we've come across ELF and DLL files, and those are formats of their own.

## Try it

1. A file starts with `KMDL` written backwards. Which bytes are they? *(`4c 44 4d 4b`. You'll meet it in the next chapter.)*
2. In a TensorRT file, `THGW` has 6,140,544 bytes. How many weights are that, at most, if they're 16-bit floats? *(3,070,272.)*

## Reference

| TensorRT | At | Length |
| --- | ---: | ---: |
| `ftrt` | 0 | 4 |
| revision | 4 | 4 |
| number of sections | 8 | 8 |
| total size | 16 | 8 |
| version, one byte for each part | 24 | 4 |
| list: tag (4), zero (4), offset (8), length (8) | 32 | 24 each |
| end mark `99 8b 8d 8b` | last | 4 |

| OM | At | Length |
| --- | ---: | ---: |
| `IMOD` | 0 | 4 |
| size of the header, 256 | 4 | 4 |
| version | 8 | 4 |
| encrypted? | hex `50` | 1 |
| name | hex `54` | 32 |
| table of partitions | 256 | |

| RKNN | At | Length |
| --- | ---: | ---: |
| `RKNN` | 0 | 4 |
| version | 8 | 8 |
| size of the model part | 16 | 8 |
| model part | 64, or 24 in old versions | as given |
| size of the JSON, and the JSON | behind it | 8, as given |

The TensorRT layout was worked out from ten published engines, OM from Huawei's open headers and six files, and RKNN from eleven files. Other versions may differ.
