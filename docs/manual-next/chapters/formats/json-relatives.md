# More ways to write it down

Seven more formats for names and values. BSON, Flux, UBJSON and FlexBuffers are binary, and protobuf's text form, DOT and oneDNN's description of a graph are plain text.

> **The question.** If they all store the same names and values, what's the point of having more than one?

## The binary ones

Take the same small thing, `{"a": 1}`, and look at how each does it:

| Format | Bytes | How it thinks |
| --- | --- | --- |
| JSON | `7b 22 61 22 3a 31 7d` | for people |
| MessagePack | `81 a1 61 01` | as short as possible |
| UBJSON | `7b 55 01 61 55 01 7d` | markers you can read: `{`, `U`, `U`, `}` |
| BSON | `0c 00 00 00 10 61 00 01 00 00 00 00` | how long it is comes first |
| FlexBuffers | `61 00 01 03 01 01 01 01 04 02 24 01` | read it from the end |

### BSON

**BSON** is from the database MongoDB. Each document starts with its total length, so a database can skip it without a look inside. Even the number 1 takes four bytes, so that it can be changed later without moving the rest. It's a format for a thing that lives.

<figure>

![BSON documents, each with its size and elements](../../diagrams/pparse/formats/bson.svg)

<figcaption>BSON: length first, and a zero at the end.</figcaption>
</figure>

**Flux**, a library for neural networks in the language Julia, stores its models in it. A Julia object becomes a document with a `tag`, a `type` and its `data`. (It has nothing to do with the image generator of the same name.)

<figure>

![A Flux model as BSON: structures with a type and data](../../diagrams/pparse/formats/flux.svg)

<figcaption>Flux: Julia stores arrays column by column. Read them row by row, and every matrix is on its side.</figcaption>
</figure>

### UBJSON

**UBJSON** wants to be binary and still legible. Its markers are letters: `S` a text, `i` a small number, `d` a float, `[` and `{` as in JSON. It also has a trick that MessagePack hasn't. A list can say once that *all* its items are floats, and how many. Then there's just number after number: `[$d#`, a count, and off it goes.

<figure>

![UBJSON: letters as markers, and typed arrays](../../diagrams/pparse/formats/ubjson.svg)

<figcaption>UBJSON: the trick with the typed list is why XGBoost chose it.</figcaption>
</figure>

### FlexBuffers

**FlexBuffers** is the brother of FlatBuffers for people without a schema. Like its brother it works with offsets. But it's written from the inside to the outside: first the small things, and then the ones that contain them. The root comes last, so you read from the end.

<figure>

![A FlexBuffers value, read from the last bytes](../../diagrams/pparse/formats/flexbuffers.svg)

<figcaption>FlexBuffers: the last byte says how wide the root is, and the one before it says what it is.</figcaption>
</figure>

You won't find it as a file. It's inside of TensorFlow Lite models, as the settings of operations that Google hasn't thought of.

There's a drawing by Randall Munroe about standards. There are fourteen of them, all competing. Somebody says that this is ridiculous, and that we need a single one for everything. In the next picture there are fifteen. But that isn't all there is to it here. Each is good at something else: MessagePack at being short, BSON at being changed, UBJSON at long rows of numbers, FlexBuffers at getting to one value fast.

## The ones that stayed text

### Protobuf as text

You know protobuf as a binary format. It has a second form for people. Where the binary one has the number of a field, this one has its name:

```text
layer {
  name: "conv1"
  type: "Convolution"
  bottom: "data"
  top: "conv1"
}
```

It looks like JSON without the commas and quotes. Caffe's `.prototxt` files are written this way, and so are TensorFlow's `.pbtxt`. To repeat something, you write it again: five layers are five times `layer { … }`, and there's no list around them.

<figure>

![Protobuf text: names, values and messages in braces](../../diagrams/pparse/formats/protobuf-text.svg)

<figcaption>Protobuf text: names instead of numbers, so a renamed field breaks old files. In the binary form, it's the other way round.</figcaption>
</figure>

### DOT

**DOT** is a language for drawing graphs, by the authors of Graphviz. Many tools can write a network in it, to make a picture:

```text
digraph {
  data -> conv1
  conv1 -> relu1
}
```

There are no weights, and the types and shapes are at best in the *captions* of the boxes. For a program that's hard to use. But sometimes a picture in a paper's supplement is all that's left of a model.

<figure>

![A DOT file: nodes with labels, and arrows between them](../../diagrams/pparse/formats/dot.svg)

<figcaption>DOT: the arrows are exact. Everything else is a caption.</figcaption>
</figure>

### oneDNN

**oneDNN** is Intel's library for computing quickly, and it isn't meant to store models. But if you ask it to, it writes down which operations it was given, as JSON. People attach such files to error reports, and that's where you'll see one.

<figure>

![A oneDNN graph dump: a few settings and a list of operations](../../diagrams/pparse/formats/onednn.svg)

<figcaption>oneDNN: two operations are connected if the output of one has the same number as the input of the other.</figcaption>
</figure>

## Summary

These formats store the same kind of thing for different purposes. Short, easy to change, good for long rows, quick to look into: no single one is best at all of them. Whichever you have in front of you, ask two questions. Where does the length of a value stand? And which end of a number comes first?

One more thing. UBJSON is where XGBoost keeps its models, and these aren't made of matrices at all.

## Try it

1. Which of the binary formats can you skip through without knowing what's inside? *(All four. Each says a value's size or its end.)*
2. Take the BSON line of the table apart. *(12 bytes in all; `10` is a 32-bit number; the name `a` with a zero; the number 1; a zero for the end.)*

## Reference

| Format | Starts with | Numbers | Extension |
| --- | --- | --- | --- |
| BSON | its own length, 4 bytes | small end first | `.bson` |
| UBJSON | `{` or `[` | large end first | `.ubj` |
| FlexBuffers | read from the last two bytes | small end first | none |
| protobuf text | a name | text | `.prototxt`, `.pbtxt` |
| DOT | `digraph` or `graph` | text | `.dot`, `.gv` |
| oneDNN graph | `{"version"` | text | `.json` |
