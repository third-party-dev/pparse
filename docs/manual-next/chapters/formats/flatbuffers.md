# FlatBuffers

A game has about sixteen thousandths of a second to draw a picture. If it takes longer, the picture stutters, and the player notices. In that time a game would rather not unpack anything.

Wouter van Oortmerssen, a game developer who was then at Google, knew all about that. Games load levels, and levels come in files. With Protocol Buffers, the file is read from start to end, and every value in it is turned into an object in memory. For a large level that's a million small objects, all of them made and thrown away again. In June 2014 came another way: arrange the bytes in the file so that the program can use them *as they are*.

It was made for games. Then phones began to run neural networks, and it turned out that a phone in the middle of a video call is in just as much of a hurry.

> **The question.** How do you arrange a file so that a program can jump to any part of it without reading what's in front, and can still cope when next year's files have parts it doesn't know?

## A treasure hunt

Protobuf was a form that you read from top to bottom. FlatBuffers is a treasure hunt. The first note says "go 20 steps from here". There you find another: "the name is 8 steps on, and the weights are 12." You only go where you want to, and never look behind the other bushes.

Every note says how far to go *from where you stand*. That's the one thing you have to keep in mind.

## A whole file, all 56 bytes

It holds the same things as the toy of the protobuf chapter: the number 300, the name "toy", and the weights 1.0 and 2.0.

```console
$ xxd -g1 toy.fb
00000000: 14 00 00 00 54 4f 59 31 0c 00 10 00 04 00 08 00  ....TOY1........
00000010: 00 00 0c 00 0c 00 00 00 2c 01 00 00 08 00 00 00  ........,.......
00000020: 0c 00 00 00 03 00 00 00 74 6f 79 00 02 00 00 00  ........toy.....
00000030: 00 00 80 3f 00 00 00 40                          ...?...@
```

It's more than twice as large as the protobuf version, for the same contents. That's the price of the hunt: the notes take up room.

<!-- $ xxd -g1 toy.fb -->
```hexdump 0-7=start 8-19=vtable 20-35=table 36-43=text 44-55=weights
00000000: 14 00 00 00 54 4f 59 31 0c 00 10 00 04 00 08 00  ....TOY1........
00000010: 00 00 0c 00 0c 00 00 00 2c 01 00 00 08 00 00 00  ........,.......
00000020: 0c 00 00 00 03 00 00 00 74 6f 79 00 02 00 00 00  ........toy.....
00000030: 00 00 80 3f 00 00 00 40                          ...?...@
```

## The hunt

### Stop 1: the start

The first four bytes are the number 20. The root of everything, the first **table**, is 20 bytes from here, at hex 14.

Next to it there are four letters, `TOY1`. That's an identifier that a format may put there. It isn't needed for reading, but it's a great help for recognizing one.

### Stop 2: the table, and back

At hex 14 is the number 12. This one counts *backwards*, as an exception. Twelve bytes before the table, at 8, is the **vtable**.

*Why the detour?* The table has the values, but it doesn't say which is which. The vtable does. It's a list of small numbers, two bytes each:

| At | Value | Means |
| --- | ---: | --- |
| 8 | 12 | the vtable is 12 bytes long, so there are four fields |
| 10 | 16 | the table is 16 bytes long |
| 12 | 4 | field 0 is 4 bytes into the table |
| 14 | 8 | field 1 is 8 bytes into the table |
| 16 | 0 | field 2 isn't there |
| 18 | 12 | field 3 is 12 bytes into the table |

### Stop 3: a number

Field 0 is at 20 + 4 = 24. There it is: `2c 01 00 00`, which is 300. Numbers are right in the table. You can use them on the spot.

### Stop 4: a text

Field 1 is at 28, and it's a note: 8. From 28, go 8 bytes, and you're at 36. There's a length of 3, and `toy`. A zero follows, which C programs are fond of.

### Stop 5: the weights

Field 3 is at 32, and says 12. So go to 44, where there's a count of 2 and then the floats.

You've reached the weights in five hops, and never looked at the text on the way there. In a file of 4 MB it would be the same five hops.

## The empty field

Field 2 was a zero. The writer had nothing to put there, so it left a zero in the vtable and no bytes in the table. The reader then uses a default from the schema.

It's also what makes old and new files work together. When a format gets a fifth field, new files have a longer vtable. An old program looks at the first four and doesn't mind. A new program that reads an old file sees that the vtable is too short for field 4, and takes the default. It's the same cure as in protobuf and GGUF, in yet another form.

*And if a hundred tables look alike?* Then they can all point back to the same vtable. Files have a lot of these: a hundred tensors, all with a shape, a type and a name. That's why it's a separate thing at all.

## The map

<figure>

![A FlatBuffers file: root offset, identifier, vtable, root table, strings and vectors](../../diagrams/pparse/formats/flatbuffers.svg)

<figcaption>Only the first eight bytes have a fixed place. Everything else is wherever the notes say.</figcaption>
</figure>

## What goes wrong

**Nothing describes the whole.** In protobuf you could read the structure without a schema. Here you can't. The vtable says that field 1 is at a certain place, but not whether that's a number or a note that leads somewhere else. The value 8 could just as well be the number eight.

**A note can lead anywhere.** Nothing keeps an offset from pointing outside of the file, or back to where you came from. A program that follows blindly runs in circles or crashes. This is why the FlatBuffers library has a *verifier*, which checks all the notes first. Some programs skip it, to save time.

**There may be gaps.** Between the parts there are often a few unused bytes, for alignment. And since nothing lists the parts, bytes that no note leads to go unnoticed. It's a good place to look if you think something was hidden.

> **Rule.** When a format works by pointers, two questions always pay off: does every pointer stay inside the file, and is there anything that no pointer reaches?

## Protobuf or FlatBuffers?

| | Protobuf | FlatBuffers |
| --- | --- | --- |
| Reading one value | from the start up to it | a few hops |
| Size | small | larger |
| Readable without a schema | the structure, yes | hardly |
| Using weights in place | no, they can start anywhere | yes, they're aligned |
| Upper limit | 2 GB | 2 GB, as offsets are 32 bits |

Neither is better. One was made to be sent, and the other to be used.

## Summary

A FlatBuffers file is tables, texts and vectors, joined by offsets that count from where they are. A table finds its fields through a vtable, and a missing entry there means "use the default". So a program can go straight to what it needs, and old and new versions get along. But without a schema, you can't tell the notes from the numbers.

In practice you'll meet it most often under the name of TensorFlow Lite.

## Try it

1. Change the text of `toy.fb` to `cat` with a hex editor. Do any offsets have to change? *(No. A longer word would be another matter.)*
2. What would you change to make field 0 disappear, without moving anything? *(Set its entry in the vtable, at 12, to 0.)*

## Reference

| Thing | Layout |
| --- | --- |
| Start | offset of the root table (4 bytes), then an optional identifier (4 letters) |
| Table | distance back to its vtable (4 bytes, signed), then the fields |
| Vtable | its own length (2), length of the table (2), one entry (2) for each field: its place in the table, or 0 |
| Text | length (4), bytes, a zero |
| Vector | count (4), elements |
| Union | two fields: which kind it is, and an offset to it |

All of it is little-endian. Offsets are unsigned, count from where they're stored, and lead forward, except for the one from a table to its vtable. This follows the FlatBuffers documentation on internals, read in December 2026.
