# ONNX

Pack for a trip through three countries and you'll soon own a collection of plug adapters. Every country has a perfectly good socket. The trouble is only that they were perfected separately.

Around 2017 the frameworks for neural networks had got into that state. Researchers liked one, and the people who ran models in products used another. For every pair, somebody had to write a converter. Four frameworks and four places to run them make sixteen converters, none of which was anyone's favorite job.

So in September 2017 Facebook and Microsoft announced a common plug. Every framework would learn to write one format, and every runtime to read it. Sixteen becomes eight. They called it ONNX, the Open Neural Network Exchange.

> **The question.** What has to be in a file so that a program that has never heard of your framework can run your model?

## A whole model, all 98 bytes

It has to hold the steps as well as the weights. Here's a network that multiplies its input by two weights:

```console
$ xxd -g1 tiny.onnx
00000000: 08 08 12 07 62 79 20 68 61 6e 64 3a 51 0a 15 0a  ....by hand:Q...
00000010: 01 78 0a 01 77 12 01 79 1a 05 73 63 61 6c 65 22  .x..w..y..scale"
00000020: 03 4d 75 6c 12 03 74 6f 79 2a 11 08 02 10 01 42  .Mul..toy*.....B
00000030: 01 77 4a 08 00 00 00 40 00 00 00 3f 5a 0f 0a 01  .wJ....@...?Z...
00000040: 78 12 0a 0a 08 08 01 12 04 0a 02 08 02 62 0f 0a  x............b..
00000050: 01 79 12 0a 0a 08 08 01 12 04 0a 02 08 02 42 02  .y............B.
00000060: 10 11                                            ..
```

You can pick out some words: `by hand`, `x`, `w`, `y`, `Mul`. And you know how to read the rest, since it's a protobuf message. The first byte, `08`, is field 1 with a number in it: 8. The next, `12`, is field 2, a text of 7 letters.

Counting it all out by hand would be no more than an exercise in patience. Let pparse do it this time:

```console
$ pparse parse tiny.onnx | head -39
node @1:0+98
  object @1:0+98
    member = "ir_version"
      int = 8
    member = "producer_name"
      string @1:4+7 = "by hand"
    member = "graph"
      object @1:13+81
        member = "node"
          array
            object @1:15+21
              member = "input"
                array
                  string @1:17+1 = "x"
                  string @1:20+1 = "w"
              member = "output"
                array
                  string @1:23+1 = "y"
              member = "name"
                string @1:26+5 = "scale"
              member = "op_type"
                string @1:33+3 = "Mul"
        member = "name"
          string @1:38+3 = "toy"
        member = "initializer"
          array
            object @1:43+17
              member = "dims"
                vector = [2]
              member = "data_type"
                int = 1
              member = "name"
                string @1:49+1 = "w"
              member = "raw_data"
                bytes @1:52+8 = h'000000400000003f'
        member = "input"
          array
            object @1:62+15
              member = "name"
```

## Reading it from the outside in

The outermost message is the **model**. It says which version of the format it uses, 8, and who made it. It also has a number that turns out to be important, `opset_import`, at the very end. We'll come back to that one.

Within it is the **graph**, and the graph has four lists:

| List | Holds |
| --- | --- |
| `node` | the operations, in an order in which they can be done |
| `initializer` | the weights |
| `input` | what comes from outside, with types and shapes |
| `output` | what goes back |

Look at the one node there is. Its type is `Mul`. Its inputs are `x` and `w`, and its output is `y`. There are no arrows and no numbers for the connections. *How does the program know that `w` is the weight?* By the name. In the initializers there's one called `w`, so that's what is meant. An operation that wants the result of this one just asks for `y`.

It's like a recipe that says "add the sauce from step 3". Everything in an ONNX graph is held together by names like that.

## Where are the weights?

An initializer has its own small label. `dims` is the shape, `data_type` 1 means `F32`, and `raw_data` is the bytes:

```console
$ pparse parse tiny.onnx | tail -1
    tensor @1:52+8 = 40003([["name", "w"], ["dtype", "F32"], ["onnx_type", 1], ["shape", [2]], ["nbytes", 8], ["stored", "raw_data"]])
$ pparse get 'tiny.onnx#ns+onnx:/w' --bytes | xxd -g1
00000000: 00 00 00 40 00 00 00 3f                          ...@...?
```

That's 2.0 and 0.5.

Some programs write the numbers in another place, a list called `float_data`, or `int64_data` for whole numbers. Both ways are legal. A reader that only knows about `raw_data` will see an empty tensor and be puzzled.

## The map

<figure>

![An ONNX model: the message, the graph in it, and one initializer](../../diagrams/pparse/formats/onnx.svg)

<figcaption>Three levels of the same thing: messages with numbered fields.</figcaption>
</figure>

## What does "Mul" mean?

Here's the hard part, and it isn't about bytes. For two programs to agree on a model, they have to agree on what each operation *does*, to the last detail. What happens if the shapes don't match? Is the last row of a picture included when the step doesn't come out even?

ONNX has a catalog for this. Each operation has a page that says precisely what it does. The catalog has versions, as things do get improved, and that's the number at the end. `opset_import` 17 says: *by "Mul" and all other names, this file means what version 17 of the catalog says*. The same name with a different number may do something slightly different.

There can be other catalogs next to it, each with its own name. If a file uses one from a certain vendor, only that vendor's program can run it. The common plug then has a fourth pin.

> **Rule.** A name in a file means what the version next to it says it means. Read both.

## What goes wrong

**It's larger than protobuf.** A protobuf message ends at 2 GB, and models don't. So a weight may live outside, in a file beside the model. In place of the bytes, there's the name of the file, an offset and a length:

```console
$ pparse parse external.onnx | grep -E '^ *tensor.*"(a|up|gone|inline)"' | sed 's/.*\["name"/["name"/; s/"onnx_type".*"stored"/... "stored"/'
["name", "a"], ["dtype", "F32"], [... "stored", "external_data"], ["location", "external.onnx.data"], ["offset", 0], ["length", 24]])
["name", "up"], ["dtype", "I64"], [... "stored", "external_data"], ["location", "../external.onnx.data"], ["offset", 0], ["length", 32]])
["name", "gone"], ["dtype", "I64"], [... "stored", "external_data"], ["location", "none.data"], ["offset", 0], ["length", 32]])
["name", "inline"], ["dtype", "U8"], [... "stored", "raw_data"]])
$ pparse get 'external.onnx#ns+onnx:/a' --bytes | xxd -g4 -e
00000000: 00000000 3f800000 40000000 40400000  .......?...@..@@
00000010: 40800000 40a00000                    ...@...@
$ pparse get 'external.onnx#ns+onnx:/up' --bytes
pparse: it refers to "../external.onnx.data", which is not a file beside this one
```

You can see where that gets interesting. The name of the file is a text that the maker of the model chose. This sample was made to be nasty: one tensor points to a folder above. With `../../../home/you/.ssh/id_rsa` in that place, a trusting program would load your private key as if it were weights. pparse doesn't leave the folder.

**Names that mean nothing.** Converters make names up. In a real file you'll find `onnx::MatMul_665` where the original had `encoder.layer.0.attention.self.query.weight`. The network is intact, and the meaning went overboard. You can often work it out again, and yannt has a chapter on how.

**Weights in disguise.** Some constants aren't in the list of initializers. They're inside a node of type `Constant`, as one of its settings. If you count the parameters of a model and come up short, look there.

## What pparse makes of it

As you saw, it's the protobuf parser with ONNX's instructions, and at the end a list of tensors is added, which is what one usually wants. The nodes can be reached by their position:

```console
$ pparse get 'tiny.onnx#ns+onnx:/graph/node/0/op_type'
string @1:33+3 = "Mul"
```

One thing is different from the formats before. There's no list in front that says where everything is, so to find all the tensors you have to go through all of the message.

> **Story. The name on the door.** Before it was ONNX, the project is said to have gone by the name of Toffee. A good many projects in this field were named by people who were hungry: there's Caffe and there's Lasagne, and Python's Pickle was there before them all.

## Summary

To run a model it has never seen, a program needs the operations, how they're connected, the weights, the shapes of inputs and outputs, and a precise definition of each operation. ONNX has all five: a list of nodes tied together by names, a list of initializers, and a versioned catalog that both sides have read. The bytes are plain protobuf.

Many formats are built just like this one, some of them older, and some in open imitation.

## Try it

1. In `tiny.onnx`, change `Mul` to `Add` with a hex editor. Is it still a valid model? *(Yes, and it now adds. Both names have three letters, so no length changes.)*
2. A model has an initializer called `b` that no node uses. Is that an error? *(No, only a waste. It may be a leftover, or something someone wanted to hide.)*

## Reference

| Message | Field | Holds |
| --- | ---: | --- |
| Model | 1 | `ir_version`, the version of the format |
| | 2, 3 | producer name and version |
| | 7 | `graph` |
| | 8 | `opset_import`: catalog name (1) and version (2) |
| | 14 | `metadata_props`, free notes |
| Graph | 1, 2, 5 | `node`, `name`, `initializer` |
| | 11, 12, 13 | `input`, `output`, `value_info` (shapes in between) |
| Node | 1, 2, 3, 4, 5 | `input`, `output`, `name`, `op_type`, `attribute` |
| Tensor | 1, 2, 8, 9 | `dims`, `data_type`, `name`, `raw_data` |
| | 4, 5, 7 | `float_data`, `int32_data`, `int64_data` |
| | 13, 14 | `external_data`, `data_location` |

Common data types: 1 `F32`, 2 `U8`, 3 `I8`, 6 `I32`, 7 `I64`, 9 `BOOL`, 10 `F16`, 11 `F64`, 16 `BF16`. There's no signature. A file that begins with `08` and a small number, followed by a readable name in field 2, is a good candidate. This follows `onnx.proto`, read in December 2026.
