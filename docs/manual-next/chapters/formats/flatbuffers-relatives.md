# More tables and offsets

If you want to know which formats are built on FlatBuffers, look at bytes 4 to 7. That's where a format may sign its name, and most have. The result reads like the guest book of a small hotel: `TFL3`, `CIR0`, `ARMN`, `KaNN`, `TOSA`, `ET12`.

A few guests haven't signed. This chapter goes through the book, and then through those who left it empty.

> **The question.** Once you can read one FlatBuffers format, what do you need to know about the next?

Of each format, really just three things: where it signs, where the weights are, and what it does that the others don't.

## Close to TensorFlow Lite

**Circle** is Samsung's version of TFLite, for its own compiler. The tables are nearly the same, with some operations added, and the signature is `CIR0`. If you know how to read one, you can read the other.

<figure>

![A Circle file, laid out like TensorFlow Lite](../../diagrams/pparse/formats/circle.svg)

<figcaption>Circle: a cousin who moved next door.</figcaption>
</figure>

**LiteRT-LM** solves a problem that TFLite has with language models. A language model isn't one network. It's two or three, plus a vocabulary, plus settings. So this format is a parcel: a signature `LITERTLM`, a table of contents, and the parts, among them complete `.tflite` files.

<figure>

![A LiteRT-LM bundle: header, list of sections, and whole files as sections](../../diagrams/pparse/formats/litertlm.svg)

<figcaption>LiteRT-LM: only the table of contents is FlatBuffers. The parts begin at multiples of 16 KB, the size of a page of memory on many phones.</figcaption>
</figure>

## From the makers of phones and chips

**MNN** is Alibaba's. It doesn't sign, so the extension has to do, along with a careful look at whether the first table makes sense. The weights aren't in a list of buffers. They're inside the operators that use them.

<figure>

![An MNN file: a table called Net, tensor names, and operators with weights in them](../../diagrams/pparse/formats/mnn.svg)

<figcaption>MNN: operators refer to tensors by number, and carry their own weights.</figcaption>
</figure>

**MindSpore Lite** is Huawei's. Its signature has gone from nothing to `MSL1` to `MSL2`, and this time that matters. Between the versions, some numbers in the list of operations were given a new meaning. That's the one thing one must never do, and a reader needs a separate schema for each.

<figure>

![A MindSpore Lite file: nodes, and a list of all tensors](../../diagrams/pparse/formats/mslite.svg)

<figcaption>MindSpore Lite: nodes point into one list of tensors, and the constant ones carry their bytes.</figcaption>
</figure>

**Arm NN** is from the company that designs the processors in nearly all phones. It signs with `ARMN`, and stores a list of layers. Each input says which layer and which output it's plugged into.

<figure>

![An Arm NN file: layers with input slots, output slots and constants](../../diagrams/pparse/formats/armnn.svg)

<figcaption>Arm NN: the connections are stored at the receiving end.</figcaption>
</figure>

**KaNN** belongs to Kalray, a French maker of processors with many cores. It's a tidy little schema of seven tables. There's an unrelated library for C called KANN, whose files start with `KAN`. Be careful with search results.

<figure>

![A KaNN file: graphs with nodes and arcs](../../diagrams/pparse/formats/kann.svg)

<figcaption>KaNN: nodes, and the arcs between them.</figcaption>
</figure>

**ESP-DL** is for Espressif's chips, the ones in smart plugs and hobby projects. It puts a header of 16 bytes in front, and then a FlatBuffers copy of ONNX: the same messages with the same names, only in the other encoding. The model may be encrypted, and the header says if it is.

<figure>

![An ESP-DL file: a 16-byte header and a model shaped like ONNX](../../diagrams/pparse/formats/espdl.svg)

<figcaption>ESP-DL: mind the header. All offsets count from the end of it.</figcaption>
</figure>

## From the frameworks

**ExecuTorch** is PyTorch's answer for phones. The file ends in `.pte`, and the signature is `ET12`. In front there's a second small header, `eh00`, which says where the weights begin. They're outside of the FlatBuffers part, so that the 2 GB don't apply to them.

<figure>

![An ExecuTorch program: a FlatBuffers part and segments of data behind it](../../diagrams/pparse/formats/executorch.svg)

<figcaption>ExecuTorch: the plan first, then the segments. Parts of the model may be handed to a special chip as an opaque block.</figcaption>
</figure>

**MegEngine**, by Megvii, has a file with a FlatBuffers part and, in front and behind it, room for test data: the maker can ship an example along with the model, so that you can check whether it still gives the right answer. It's a surprisingly rare idea.

<figure>

![A MegEngine model, with optional test data before and after](../../diagrams/pparse/formats/megengine.svg)

<figcaption>MegEngine: a model that can bring its own exam.</figcaption>
</figure>

**TOSA** isn't a product but an agreement. It's a short list of basic operations that a chip should offer, so that everything else can be built from them. Files with the signature `TOSA` are mostly used to test chips and compilers. Its version 0.80 and 1.0 number the operations differently, so look at the version first.

<figure>

![A TOSA graph: a version, then blocks of operators and tensors](../../diagrams/pparse/formats/tosa.svg)

<figcaption>TOSA: operators find their inputs by name, as in ONNX.</figcaption>
</figure>

**JAX export** stores one function rather than a model. FlatBuffers describes what goes in and what comes out. The function itself is a block in yet another format, StableHLO, that a compiler understands. Usually there aren't any weights in it at all, since for JAX they're an input like any other.

<figure>

![A JAX exported function: tables around a module of MLIR bytecode](../../diagrams/pparse/formats/jax-export.svg)

<figcaption>JAX: the wrapping is FlatBuffers. The present is something else.</figcaption>
</figure>

## The guest book

| Format | Bytes 4 to 7 | Extension | Weights |
| --- | --- | --- | --- |
| TensorFlow Lite | `TFL3` | `.tflite` | list of buffers |
| Circle | `CIR0` | `.circle` | list of buffers |
| Arm NN | `ARMN` | `.armnn` | in constant layers |
| MindSpore Lite | `MSL1`, `MSL2` or none | `.ms` | in the list of tensors |
| KaNN | `KaNN` | `.kgraph` | in the nodes |
| TOSA | `TOSA` | `.tosa` | in the tensors |
| ExecuTorch | `ET12` | `.pte` | segments behind the tables |
| MNN | none | `.mnn` | in the operators |
| JAX export | none | any | usually none |
| MegEngine | after a size and maybe test data | `.mge` | in the operators |
| ESP-DL | after 16 bytes; the file begins with `EDL2` | `.espdl` | like ONNX |
| LiteRT-LM | after 32 bytes; the file begins with `LITERTLM` | `.litertlm` | in the parts |

> **Rule.** An offset counts from somewhere. If a file has a header in front of the part you're reading, find out whether the offsets know about it.

## Summary

For the next FlatBuffers format, you need its schema, where it signs, and where it puts the weights: in a list of buffers, in the tensors, in the operators, or behind everything. Several have a header of their own in front, and then all offsets shift. When a format reuses old numbers for new things, the version decides which schema is right.

So far, every file has told us *what is there*. The next family doesn't do that. It tells us *what to do*, and it's time to look at the pickle.

## Try it

1. A file has `1c 00 00 00 43 49 52 30` at its start. What is it, and where's the root table? *(Circle; at 28.)*
2. An `.espdl` file has the bytes `20 00 00 00` at offset 16. Where's the root table in the file? *(At 16 + 32 = 48.)*
