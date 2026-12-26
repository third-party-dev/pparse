# Protocol Buffers

In the early 2000s, engineers at Google had a problem with their search engine, and it wasn't searching. The program that took a question had to send it to the programs that kept the index, and the message had a fixed layout. Every time somebody wanted to add a detail to the message, thousands of machines had to be updated at the same moment. As that's impossible, the code filled up with lines that said: *if the version is 3, do this, and if it's 5, do that*.

Their way out was to number the parts of a message. Old programs skip numbers they don't know. New programs cope when a number is missing. Nobody has to be updated at the same moment as anybody else.

It worked so well that it spread through the whole company, and in 2008 Google gave it away. Today a large share of the world's model files, ONNX and TensorFlow among them, are messages of this kind. The machinery is always the same. That's what this chapter is about, and the next two then come almost for free.

> **The question.** How can you read a file when you don't know what its parts mean, and still never lose your place in it?

## Fill in the boxes

You've met something like this on paper. A tax form has numbered boxes. You fill in box 1 and box 14, leave the others empty, and nobody has to write "box 2: nothing".

The number is all that identifies a box. To know that box 14 is for the home office, you need the instructions that came with the form. But even without them you can *read* the form. You can see that box 14 says 300.

Protocol Buffers, or **protobuf**, is a filled-in form with only the filled boxes on it. A box is called a **field**. The instructions are a separate file called the **schema**.

## A whole message, all 24 bytes

```console
$ xxd -g1 toy.pb
00000000: 08 ac 02 12 03 74 6f 79 1a 04 08 03 10 04 22 08  .....toy......".
00000010: 00 00 80 3f 00 00 00 40                          ...?...@
```

No signature and no header. It begins with the first field right away.

<!-- $ xxd -g1 toy.pb -->
```hexdump 0-2=field_1 3-7=field_2 8-13=field_3 14-23=field_4
00000000: 08 ac 02 12 03 74 6f 79 1a 04 08 03 10 04 22 08  .....toy......".
00000010: 00 00 80 3f 00 00 00 40                          ...?...@
```

## Taking it apart

Each field starts with a byte that says two things at once: *which box* and *what sort of thing is in it*. The sort is in the last three bits and the number of the box is in the rest. The tools for that are division and remainder:

| Byte | Divided by 8 | Remainder | So |
| --- | ---: | ---: | --- |
| `08` | 1 | 0 | box 1, a whole number follows |
| `12` | 2 | 2 | box 2, a length and that many bytes follow |
| `1a` | 3 | 2 | box 3, the same |
| `22` | 4 | 2 | box 4, the same |

That little byte is called the **tag**.

### Box 1: a number of flexible size

After `08` comes `ac 02`, and it means 300. Small numbers are much more common than large ones, so protobuf doesn't spend four bytes on each. It uses seven bits of a byte for the number, and the eighth says whether more is coming.

```text
ac = 1 0101100     there's more; this part is 44
02 = 0 0000010     that's all;   this part is 2
44 + 2 × 128 = 300
```

It's called a **varint**, and it's little-endian in sevens. A number up to 127 takes one byte.

### Box 2: some text

`12`, then the length 3, then `toy`. As the length comes first, a reader that doesn't care can jump.

### Box 3: a form in a form

`1a`, a length of 4, and then `08 03 10 04`. Look at those four bytes: that's box 1 with a 3 in it, and box 2 with a 4. It's another message, with boxes of its own numbering.

*How can you tell that it's a message and not text?* From the bytes alone, you can't. The tag only says "4 bytes". Remainder 2 is used for texts, for messages and for raw data alike. That's where you need the schema, or a good guess.

### Box 4: raw numbers

Another length, 8, and then something with the look of floats: 1.0 and 2.0. In a model file, this is where the weights are.

## The schema

The instructions for our form might look like this:

```text
message Toy {
  int32  size    = 1;
  string name    = 2;
  Point  corner  = 3;
  repeated float weights = 4;
}
message Point { int32 x = 1;  int32 y = 2; }
```

The numbers behind the equals signs are what's in the file. The names aren't, anywhere. Rename `weights` to `bananas` and not one byte changes.

This is the key to how it ages so well. A new field gets a new number, and old programs step over it. A field that's no longer wanted is left out, and its number is never used again. The only sin is to give an old number a new meaning.

## The map

<figure>

![A protobuf message as a strip of numbered fields, each with a tag, a length and a value](../../diagrams/pparse/formats/protobuf.svg)

<figcaption>Fields in a row, with nothing in between. A field with a length can be stepped over.</figcaption>
</figure>

## What goes wrong

**There's no way to recognize one.** Nearly any short run of bytes can be read as a protobuf message with odd fields. So a program needs to look at whether the boxes make sense for some schema that it knows.

**There's no table of contents.** To find box 7, you walk past boxes 1 to 6. That's quick when they have lengths and slow when there are a million of them.

**There are two gigabytes.** Lengths in most implementations are held in 32-bit signed numbers, so a message can't exceed 2 GB. When protobuf was designed, that was an absurd size for a message. Then came large language models. You'll see in the next chapter what people did about it.

**Order isn't promised.** Fields usually come in the order of their numbers, but nothing forces a program to write them like that. A field may even appear twice. For most kinds, the last one counts.

> **Rule.** Without the schema you can read the structure but not the meaning. Say which one you're reporting.

## What pparse makes of it

Without any schema you get numbers for names, and a guess about what's nested:

```console
$ pparse parse toy.pb --parser protobuf
node @1:0+24
  object @1:0+24
    member = 1
      int = 300
    member = 2
      string @1:5+3 = "toy"
    member = 3
      object @1:10+4
        member = 1
          int = 3
        member = 2
          int = 4
    member = 4
      bytes @1:16+8 = h'0000803f00000040'
```

That's already good enough to explore an unknown file. (You have to name the parser, since the file could be anything.) If pparse has a schema, the numbers turn into names. That's all that ONNX support is: the same parser and a different set of instructions.

> **Aside.** If you ever need to look at a protobuf file on a machine without pparse, the official tool has a similar trick: `protoc --decode_raw < toy.pb`.

## Summary

A protobuf message is a row of fields. Each begins with a tag that gives its number and its sort, so you always know how far to step, even over something you've never heard of. What the numbers mean is in a schema outside of the file. This lets formats grow for decades without breaking, and it leaves you guessing if you don't have the schema.

Luckily, the most important model format that's built on it comes with a very well-known one.

## Try it

1. What does the tag `4a` say? *(Hex 4a is 74, which is 9 × 8 + 2: field 9, with a length.)*
2. Decode the varint `96 01`. *(22 + 1 × 128 = 150.)*
3. Why does a field number above 15 cost an extra byte? *(16 × 8 is 128, and that doesn't fit into seven bits.)*

## Reference

| Remainder | Then comes | Used for |
| ---: | --- | --- |
| 0 | a varint | whole numbers, yes and no, choices from a list |
| 1 | 8 bytes, little-endian | `double`, fixed 64-bit numbers |
| 2 | a varint with the length, then the bytes | text, raw data, messages, packed lists of numbers |
| 3, 4 | start and end of a group | old files only |
| 5 | 4 bytes, little-endian | `float`, fixed 32-bit numbers |

Tag = field number × 8 + remainder, itself written as a varint. Negative numbers of type `int32` always take ten bytes; the types `sint32` and `sint64` avoid this by counting 0, -1, 1, -2, 2 and so on. This follows Google's page on the encoding of Protocol Buffers.
