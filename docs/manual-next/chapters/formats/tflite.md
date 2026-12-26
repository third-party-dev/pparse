# TensorFlow Lite

When you ask a phone for the time in a noisy kitchen, a small network is listening for its name. It's been listening all day. It has a few hundred kilobytes to live on, and it mustn't warm up your pocket.

Models for jobs like that are usually TensorFlow Lite files. The format came out in 2017, and it's on more devices than any other in this book. In 2024 Google renamed the project LiteRT. The files are still called `.tflite`, and nothing in them has changed.

> **The question.** What do you change about a model file when the program that reads it is on a phone, or on a chip that costs a dollar?

## The first bytes

A `.tflite` is a FlatBuffers file. This is a small one for testing:

```console
$ xxd -g1 -l 64 tiny.tflite
00000000: 1c 00 00 00 54 46 4c 33 14 00 20 00 04 00 08 00  ....TFL3.. .....
00000010: 0c 00 10 00 14 00 00 00 18 00 1c 00 14 00 00 00  ................
00000020: 03 00 00 00 18 00 00 00 7c 00 00 00 2c 05 00 00  ........|...,...
00000030: 38 05 00 00 c4 05 00 00 f4 05 00 00 03 00 00 00  8...............
```

You can take the first hops yourself. The root is at `1c`, which is 28. The identifier is `TFL3`. At 28 is `14 00 00 00`, so the vtable is 20 bytes back, at 8. It's 20 bytes long (`14 00`), and the first field is at 28 + 4 = 32, where it says 3: the version.

That's enough by hand. From here on, pparse does the hopping.

## What's in it

The root table is called `Model`. It has four lists that matter:

| List | Holds |
| --- | --- |
| `operator_codes` | the kinds of operation that this model uses |
| `subgraphs` | the networks, each with its tensors and operators |
| `buffers` | the bytes, including the weights |
| `metadata` | notes |

Here are the tensors, shortened to a few columns:

```console
$ pparse parse tiny.tflite | grep '^    tensor' | sed 's/\["tflite_type", [0-9]*\], //' | cut -d[ -f2-13 | cut -c1-125 | head -5
["name", "cond"], ["subgraph", 0], ["index", 0], ["dtype", "BOOL"], ["shape", [1]], ["buffer", 0], ["nbytes", 1]])
["name", "x"], ["subgraph", 0], ["index", 1], ["dtype", "F32"], ["shape", [1, 4]], ["buffer", 0], ["nbytes", 16]])
["name", "w"], ["subgraph", 0], ["index", 2], ["dtype", "F32"], ["shape", [1, 4]], ["buffer", 1], ["nbytes", 16]])
["name", "y"], ["subgraph", 0], ["index", 3], ["dtype", "F32"], ["shape", [1, 4]], ["buffer", 0], ["nbytes", 16]])
["name", "q"], ["subgraph", 0], ["index", 4], ["dtype", "I8"], ["shape", [2, 2]], ["buffer", 2], ["nbytes", 4]])
```

And here's what's unusual. In ONNX, a tensor in the list was a weight. In TFLite, *every* tensor is in the list, including the ones that only exist while the model runs: the input, the output and all the steps in between.

*How do you know which ones are weights?* Each tensor has the number of a buffer. If that buffer has bytes in it, it's a weight. If it's empty, it's a place that will be filled later. `w` uses buffer 1, and that has 16 bytes. `x` uses buffer 0, which is always empty. It's the format's way of saying "nothing here".

```console
$ pparse get 'tiny.tflite#ns+tflite:/w' --bytes | xxd -g4 -e
00000000: 3f800000 40000000 40400000 40800000  ...?...@..@@...@
```

## Why describe tensors that don't exist?

Because a phone likes to know in advance. With all shapes and types on the table, the program can work out before it starts how much memory it needs at the worst moment. It takes that much once, and never asks for more. On a chip without an operating system, that's the only way it can work at all.

There's a second benefit. The weights lie in the file at addresses that suit the processor, so they can be used from there. The model isn't "loaded". It's opened.

## Numbers with a scale

Most models for phones don't compute with floats. They use whole numbers from -128 to 127, because these are smaller and much quicker. But a weight of 0.37 isn't a whole number. So the tensor carries a rule for getting back:

```text
real value = scale × (stored value − zero point)
```

The rule is stored with the tensor, under `quantization`. In our toy, `q` has two rows, and a scale and zero point for each:

```console
$ pparse parse tiny.tflite | grep -A7 '"quantization"' | head -8
                member = "quantization"
                  object @1:516+4
                    member = "scale"
                      vector @1:536+8 = [0.5_2, 0.25_2]
                    member = "zero_point"
                      vector @1:548+16 = [0, 1]
                    member = "quantized_dimension"
                      int = 0
$ pparse get 'tiny.tflite#ns+tflite:/q' --bytes | xxd -g1
00000000: 01 02 03 04                                      ....
```

The stored values are 1, 2 in the first row, and 3, 4 in the second. With scale 0.5 and zero point 0, the first row means 0.5 and 1.0. With 0.25 and 1, the second means 0.5 and 0.75.

A scale for each row is common in real models too, only that it's usually one for each filter of a convolution.

## The map

<figure>

![A TensorFlow Lite file: offset, identifier, tables, buffers, and extras](../../diagrams/pparse/formats/tflite.svg)

<figcaption>A tensor points to a buffer by its number, and the buffer has the bytes.</figcaption>
</figure>

The drawing shows two additions at the end. Models beyond 2 GB can put buffers *behind* the FlatBuffers part, where 32-bit offsets don't matter. And there may be a ZIP archive glued on, with a list of labels, for example. A ZIP is found from its end, and a FlatBuffers file from its start, so the two don't get in each other's way. One file is then two valid files at once.

## Programs in programs

Our toy has three subgraphs. The second and third belong to an `If`: the first network decides, and then runs one or the other. That's why a tensor's name isn't enough to find it. Both of these have one called `a`:

```console
$ pparse get 'tiny.tflite#ns+tflite:/a?id.subgraph=1' | cut -c1-60
tensor = 40003([["name", "a"], ["subgraph", 1], ["index", 0]
$ pparse get 'tiny.tflite#ns+tflite:/a?id.subgraph=2' | cut -c1-60
tensor = 40003([["name", "a"], ["subgraph", 2], ["index", 0]
```

## What goes wrong

**Names that are a mouthful.** The converter joins several layers into one where it can, and then joins their names as well, with semicolons. This is one tensor in a real model:

```console
$ pparse parse mobilenet.tflite | grep -o '"functional_1/dense_1[^"]*"' | tail -1 | tr ';' '\n'
"functional_1/dense_1/MatMul
functional_1/dense_1/Relu
functional_1/dense_1/BiasAdd"
```

It isn't pretty, but it's a small treasure. It tells you which layers of the original went into it.

**An operation nobody knows.** Besides the built-in operations, a model can use a *custom* one that has only a name, like `MyOp` in our toy. What it does isn't in the file. Without the program that belongs to it, the model can't run, and you can't know what it would have done.

**Old and new codes.** The kind of operation used to be stored in a single byte. When there were more than 127, a second field was added, and the old one now holds 127 at most. A reader should take the larger of the two. pparse shows both, as `deprecated_builtin_code` and `builtin_code`.

> **Aside.** The version number in the file has been 3 since the beginning. New things are added as new fields, so there was never a reason to count up. The number of the version says very little, and the metadata entry `min_runtime_version` says rather more.

## Summary

For a small device, you store the model so that it can be used where it lies. You list all tensors, even those without data, so that memory can be planned. And you replace floats by small whole numbers with a scale. In TFLite, the first comes from FlatBuffers, the second from its table of tensors, and the third from the `quantization` that each tensor may have.

These ideas were good enough to be taken up all over the place. The next chapter meets eleven others.

## Try it

1. A tensor in a `.tflite` points to buffer 7, and buffer 7 is empty. Is something missing? *(No. It's a tensor that is computed when the model runs.)*
2. With scale 0.02 and zero point -5, what's the real value of the stored value 45? *(0.02 × 50 = 1.0.)*

## Reference

| Table | Fields worth knowing |
| --- | --- |
| Model | `version`, `operator_codes`, `subgraphs`, `description`, `buffers`, `metadata`, `signature_defs` |
| SubGraph | `tensors`, `inputs`, `outputs`, `operators`, `name` |
| Tensor | `shape`, `type`, `buffer`, `name`, `quantization` |
| Operator | `opcode_index`, `inputs`, `outputs`, `builtin_options` |
| Buffer | `data`, or `offset` and `size` for bytes behind the FlatBuffers part |

Tensors, operators and buffers are referred to by their position in a list, counted from 0. An input of -1 means "left out". Common types: 0 `F32`, 1 `F16`, 2 `I32`, 3 `U8`, 4 `I64`, 6 `BOOL`, 9 `I8`, 17 `I4`. The identifier `TFL3` is at offset 4. This follows TensorFlow's `schema.fbs`, read in December 2026.
