# TensorFlow checkpoints

A checkpoint is a copy of a model that's written while it's still in training. TensorFlow's consists of an index and of files with nothing but numbers, and this chapter shows how to find a tensor in them.

> **The question.** How do you find a tensor that's spread over the files of a hundred machines?

## One index, many shards

Training a large model takes weeks, on hundreds of machines, and one of them will fail. So every hour or so, the whole thing writes down where it is. That has to be quick, since a thousand processors are waiting. All machines write at the same time, each into a file of its own, and afterwards there has to be something that knows what's where.

After saving, you find something like this:

```console
$ ls bundle.*
bundle.data-00000-of-00002
bundle.data-00001-of-00002
bundle.index
```

The two `.data` files are the **shards**. They're nothing but numbers, back to back, without any header. The `.index` knows everything about them. TensorFlow calls the lot a **bundle**.

```console
$ pparse parse bundle.index | sed -n '4,8p' | cut -c1-190
  tensor = 40003([["name", "layer_0/kernel"], ["dtype", "F32"], ["type", 1], ["shape", [3, 1]], ["file", ".data-00000-of-00002"], ["offset", 0], ["length", 12], ["crc32c", 910826237]])
  tensor = 40003([["name", "layer_1/bias"], ["dtype", "F16"], ["type", 19], ["shape", [2]], ["file", ".data-00001-of-00002"], ["offset", 2], ["length", 4], ["crc32c", 3620379966]])
  tensor = 40003([["name", "layer_1/kernel"], ["dtype", "F32"], ["type", 1], ["shape", [3, 2]], ["file", ".data-00000-of-00002"], ["offset", 12], ["length", 24], ["crc32c", 935381325]])
  tensor = 40003([["name", "layer_10/bias"], ["dtype", "F16"], ["type", 19], ["shape", [11]], ["file", ".data-00001-of-00002"], ["offset", 6], ["length", 22], ["crc32c", 2371257896]])
  tensor = 40003([["name", "layer_10/kernel"], ["dtype", "F32"], ["type", 1], ["shape", [3, 11]], ["file", ".data-00000-of-00002"], ["offset", 36], ["length", 132], ["crc32c", 2034941434]])
```

For each tensor there's a type, a shape, the file, the offset and the length, and a checksum. You've known this since Safetensors. It's the list and the numbers, only that the list is a file of its own.

## Look at the order

Now look at the names:

```console
$ pparse parse bundle.index | grep -o 'layer_[0-9]*/kernel' | sed -n '1,14p' | tr '\n' ' '
layer_0/kernel layer_1/kernel layer_10/kernel layer_11/kernel layer_12/kernel layer_13/kernel layer_14/kernel layer_15/kernel layer_16/kernel layer_17/kernel layer_18/kernel layer_19/kernel layer_2/kernel layer_20/kernel
```

After `layer_1` comes `layer_10`, and `layer_2` only after `layer_19`. That's how a dictionary would do it, letter by letter. The list isn't in the order of the network. It's **sorted**.

And here's the reason. The index isn't a TensorFlow invention. It's a table that Google uses in its databases, made for billions of entries, and later known to the public through a small library called LevelDB. It works like a printed dictionary.

You don't read a dictionary from the front. You look at the words in the corners of the pages, find the page where yours has to be, and only read that. The table has such corners, too. The entries are in **blocks**, and at the end there's a block that says which word is the last one of each.

Sorting has a second benefit. Neighbors look alike: `layer_10/bias`, `layer_10/kernel`. So a name is stored as "the first 9 letters as before, then `kernel`". It's the back reference from the chapter on compression, made of the simplest stuff.

## Read it from the end

Like a ZIP, the table is read from the back. The last 48 bytes are the footer:

```console
$ xxd -g1 -s -48 bundle.index
00000758: e8 0d 08 f5 0d 5e 00 00 00 00 00 00 00 00 00 00  .....^..........
00000768: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00  ................
00000778: 00 00 00 00 00 00 00 00 57 fb 80 8b 24 75 47 db  ........W...$uG.
```

<!-- $ xxd -g1 -s -48 bundle.index -->
```hexdump 0-5=places 6-39=unused 40-47=signature
00000758: e8 0d 08 f5 0d 5e 00 00 00 00 00 00 00 00 00 00  .....^..........
00000768: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00  ................
00000778: 00 00 00 00 00 00 00 00 57 fb 80 8b 24 75 47 db  ........W...$uG.
```

The first few bytes are two places in the file, each as an offset and a length. They're in the packed numbers that you know from protobuf. `f5 0d 5e` is the second: the index block is at 1,781 and has 94 bytes.

At the very end is the signature.

> **Story. Where do magic numbers come from?** Some are initials, and some are words that can be spelled with the digits of hex, such as `ca fe ba be`. This one comes from a machine. The authors of LevelDB took the address of their website, computed a checksum of it, and used the first half. They wrote that down in a comment, so you can do it yourself:
>
> `echo http://code.google.com/p/leveldb/ | sha1sum`
>
> The website has long been closed. Its checksum is at the end of every TensorFlow checkpoint.

```console
$ echo http://code.google.com/p/leveldb/ | sha1sum | cut -c1-16
db4775248b80fb57
```

Compare that with the last eight bytes, and mind the byte order.

## What's in an entry

The key is the tensor's name. The value is a small protobuf message, `BundleEntryProto`, with the type, shape, shard, offset, size and checksum. There's one special entry, whose name is *empty*. It sorts before all the others, and holds the number of shards and the byte order.

When one tensor is too large for a machine, it's cut into slices. Then the entry for the tensor only has a list of slices, and there's an entry for each one:

```console
$ pparse parse sliced.index | sed 's/, \["dtype".*\["file"/, ... ["file"/' | cut -c1-175 | sed -n '2,3p'
  slice = 40003([["name", "split 0,2:-"], ["tensor", "split"], ["extents", [[0, 2], [0, null]]], ... ["file", ".data-00000-of-00001"], ["offset", 0], ["length", 16], ["crc32c"
  slice = 40003([["name", "split 2,2:-"], ["tensor", "split"], ["extents", [[2, 2], [0, null]]], ... ["file", ".data-00000-of-00001"], ["offset", 16], ["length", 16], ["crc32c
```

The first slice has rows 0 and 1, and the second has rows 2 and 3.

## What goes wrong

**You only have the index.** Then you know what the model looks like, with all names and shapes, but have no weights. It's more than nothing: often it's enough to tell what a model is.

**You only have the shards.** Then you have a heap of numbers. Nothing in them says where one tensor ends and the next begins.

**Things that aren't weights.** A checkpoint is made for going on with the training. So it also has the state of the optimizer, which is often twice as large as the model, and a counter of steps, such as `step` or `global_step`. In our file:

```console
$ pparse parse bundle.index | tail -1 | cut -c1-120
  tensor = 40003([["name", "step"], ["dtype", "I64"], ["type", 9], ["shape", []], ["file", ".data-00001-of-00002"], ["of
```

**An entry that can't be right.** In TensorFlow 2 you'll find a tensor named `_CHECKPOINTABLE_OBJECT_GRAPH`. It's a protobuf message disguised as a text tensor, and says how the objects of the program were connected.

## The folder

A **SavedModel** is a checkpoint with the graph. It's a folder with `saved_model.pb`, which is a protobuf file, and `variables/`, which is a bundle. You've met the first of them among the protobuf relatives, and now you know the other half.

<figure>

![A SavedModel folder, with its index and data shards](../../diagrams/pparse/formats/tf.svg)

<figcaption>The index names the shard, the offset and the size. The shards have no idea what they contain.</figcaption>
</figure>

<figure>

![The table behind the index: blocks of sorted entries, an index block and a footer](../../diagrams/pparse/formats/tf-table.svg)

<figcaption>The table itself. LevelDB files look the same.</figcaption>
</figure>

## Summary

You write an index. The machines write plain numbers into shards, and one sorted table says for every name in which shard it is, where, and how long. The table is a dictionary: read the footer, find the block, read the block. Without the index, the shards are only noise.

This works well for hundreds of files. What if there are a million?

## Try it

1. Why does the entry with the empty name always come first? *(Nothing sorts before nothing.)*
2. A shard has been lost. Can you say which weights are gone? *(Yes, exactly. The index has the shard's number for each.)*

## Reference

| Part of the table | Is |
| --- | --- |
| Data block | entries, then restart points; 1 byte for the compression and 4 for a checksum follow |
| Entry | shared length, new length, value length (varints), new letters, value |
| Index block | the last key of each block, and where it is |
| Footer, 48 bytes | places of two blocks, unused bytes, `57 fb 80 8b 24 75 47 db` |

| Extension | Is |
| --- | --- |
| `.index` | the table |
| `.data-00000-of-00002` | shard 0 of 2 |
| `.meta` | the graph, in TensorFlow 1 |
| `checkpoint` | a small text that names the latest checkpoint |
| `.ckpt` | an older kind: the same table with the weights inside |

This follows TensorFlow's `tensor_bundle.h` and LevelDB's `table_format.md`, read in December 2026.
