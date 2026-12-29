# PyTorch

<!-- files from: pickle -->

A PyTorch file, `.pt`, `.pth` or `.bin`, is a ZIP archive with a pickle in it and the weights beside that. This chapter shows how to find a tensor in it, and what PyTorch has done about the danger of pickles.

> **The question.** What is in a `.pt` file, where are the weights, and what did PyTorch do about the danger?

## A bag with a leaflet

A PyTorch file has two kinds of things, and it keeps them apart. There's one pickle, the leaflet from the last chapter, that says how the objects are put together. And there are the weights, in separate bags with numbers on them. Everything is in one box: a ZIP archive.

```console
$ python3 -m zipfile -l torch.pt | cut -c1-32,67-
File Name                                Size
torch/data.pkl                            171
torch/byteorder                             6
torch/data/0                               16
torch/version                               2
torch/.data/serialization_id               40
```

That's what `torch.save({"weight": tensor})` makes. The leaflet is `data.pkl`, and `data/0` is bag number 0.

*Why not put the weights into the pickle?* Because then you'd have to go through all of them to get to the end. Kept apart, they can be loaded one at a time, or straight from the disk.

## What the leaflet says about a tensor

Here's the pickle, with the shelf left out. It's the only long listing in this chapter, and it's worth it:

```console
$ unzip -p torch.pt torch/data.pkl > data.pkl
$ python3 -m pickletools data.pkl | grep -v BINPUT
    0: \x80 PROTO      2
    2: }    EMPTY_DICT
    5: X    BINUNICODE 'weight'
   18: c    GLOBAL     'torch._utils _rebuild_tensor_v2'
   53: (    MARK
   54: (        MARK
   55: X            BINUNICODE 'storage'
   69: c            GLOBAL     'torch FloatStorage'
   91: X            BINUNICODE '0'
   99: X            BINUNICODE 'cpu'
  109: K            BININT1    4
  111: t            TUPLE      (MARK at 54)
  114: Q        BINPERSID
  115: K        BININT1    0
  117: K        BININT1    2
  119: K        BININT1    2
  121: \x86     TUPLE2
  124: K        BININT1    2
  126: K        BININT1    1
  128: \x86     TUPLE2
  131: \x89     NEWFALSE
  132: c        GLOBAL     'collections OrderedDict'
  159: )        EMPTY_TUPLE
  160: R        REDUCE
  163: t        TUPLE      (MARK at 53)
  166: R    REDUCE
  169: s    SETITEM
  170: .    STOP
highest protocol among opcodes = 2
```

Follow the pile, and you find one call: `_rebuild_tensor_v2`. Its arguments are the tensor:

| Argument | Here | Means |
| --- | --- | --- |
| storage | `('storage', FloatStorage, '0', 'cpu', 4)` | bag 0, with 4 floats, was on the CPU |
| offset | 0 | begin with element 0 of the bag |
| size | (2, 2) | the shape |
| stride | (2, 1) | how many elements to step |
| requires_grad | False | not needed for reading |
| hooks | an empty `OrderedDict` | not needed for reading |

The storage is made by an instruction that we've only had in the table: BINPERSID. It means "ask the program around me". The pickle doesn't know about bags. It only says, "I need the one with this label", and PyTorch gets it.

## Bags and steps

*What's a stride?* It says how far apart neighbors are in the bag. Here it's (2, 1): to go down a row, step 2 elements; to go right by a column, step 1. That's row order, as in the chapter on tensors.

PyTorch stores strides because that makes some operations free. To transpose a matrix, it doesn't move a single number. It swaps the strides to (1, 2) and calls it done. The same bag now has two tensors that look into it, each in its own way.

That matters when you read files. Two tensors can share a bag, whole or in part. If you add up the sizes of all tensors, you may get more than there is in the file. And a tensor can be a small window on a large bag: ten numbers, with ten million behind them that nobody sees.

> **Rule.** In a PyTorch file, a tensor is a *view*: a bag, a starting point, a shape and steps. Don't take the bag for the tensor.

pparse puts it all together:

```console
$ pparse get 'torch.pt#ns+pytorch:/weight' | sed 's/\], \[/],\n    [/g'
tensor @1:448+16 = 40003([["name", "weight"],
    ["dtype", "float32"],
    ["shape", [2, 2]],
    ["stride", [2, 1]],
    ["storage_offset", 0],
    ["storage_key", "0"],
    ["storage_numel", 4],
    ["location", "cpu"],
    ["itemsize", 4],
    ["nbytes", 16],
    ["requires_grad", false]])
$ pparse get 'torch.pt#ns+pytorch:/weight' --bytes | xxd -g4 -e
00000000: 3f800000 40000000 40400000 40800000  ...?...@..@@...@
```

## Weights, or everything

There are two ways to save a model, and the difference is large.

The first is to save the weights: a dictionary from names to tensors, called a **state dict**. That's what we had. The leaflet needs hardly anything besides `_rebuild_tensor_v2`.

The second is to save the model itself, as an object. Then every layer is a Python object of some class, and all of these classes have to be fetched. YOLO models are saved like this. Here's what one asks for:

```console
$ unzip -p yolo11n.pt yolo11n/data.pkl > yolo.pkl
$ python3 names.py yolo.pkl | sort -u | head -12
__builtin__ set
collections OrderedDict
torch FloatStorage
torch HalfStorage
torch LongStorage
torch.nn.modules.activation SiLU
torch.nn.modules.batchnorm BatchNorm2d
torch.nn.modules.container ModuleList
torch.nn.modules.container Sequential
torch.nn.modules.conv Conv2d
torch.nn.modules.linear Identity
torch.nn.modules.pooling MaxPool2d
$ python3 names.py yolo.pkl | sort -u | wc -l
29
```

These are the names of the building blocks of the network, and nothing in this list looks out of place. To load the file with Python, you need the `ultralytics` package, in a version whose classes still have these names. If a class has been renamed, the file can't be loaded anymore. The weights are all there, and there's no way in. (With pparse there is, as it only reads the names.)

That's why people recommend state dicts. It's for safety, and also so that the file still opens in five years.

## The door gets a lock

PyTorch grew out of a library called Torch, whose users wrote their programs in Lua. When a group of them began to move it to Python in 2016, they took what Python had at hand to store a model, and that was `pickle`. It was a sensible choice for researchers who saved their own work and loaded it again on Monday. Then people started to pass these files on, and the leaflet, meant for your own workshop, went out to strangers by the million.

The danger was known from the beginning, and the documentation warned about it. Warnings didn't help much.

So `torch.load` got a switch, `weights_only`. With it, PyTorch uses a small machine of its own that only fetches names from a list: tensors, storages, and a few harmless things. Everything else is refused. At first you had to turn it on. Since version 2.6, it's on unless you turn it off.

> **Story. The lock with a gap.** In April 2025 came a sobering message. A researcher, Ji'an Zhou, had found a way to run commands in spite of `weights_only=True`, in versions up to 2.5.1. The new machine was fine. But `torch.load` could still read a very old kind of file, and that part of the code hadn't been locked. Those who had done everything right, and set the switch, were open all the same. Version 2.6.0 fixed it. *When you look for weaknesses, look at the old formats that are still supported for the sake of kindness.*

The other way out is a format that can't do anything at all. That's Safetensors, and now you know what it was a reaction to.

## Older files

Before PyTorch 1.6, a `.pt` wasn't a ZIP. It was several pickles in a row, and then the bags:

```console
$ pparse parse torch-legacy.pt | grep '^  [a-z]' | cut -c1-86
  magic_number @1:0+15 = 40003([["protocol", 2]])
  protocol_version @1:15+6 = 40003([["protocol", 2]])
  sys_info @1:21+116 = 40003([["protocol", 2]])
  saved_object @1:137+185 = 40003([["protocol", 2]])
  storage_keys @1:322+28 = 40003([["protocol", 2]])
  tensor @1:358+16 = 40003([["name", "weight"], ["dtype", "float32"], ["shape", [2, 2]
  storage @1:358+16 = 40003([["key", "96759366147200"], ["numel", 4]])
```

The first pickle is just a large number, for recognizing the format. The second is a version, and the third is about the computer. The fourth is the leaflet, and the fifth is a list of labels: it says in what order the bags come. Behind it are the weights.

Files like these are still around, often as `pytorch_model.bin`. Even earlier there was a kind based on tar, which is the one in the story above.

## The map

<figure>

![PyTorch files: a ZIP with a pickle and numbered storages, and the older run of pickles](../../diagrams/pparse/formats/pytorch.svg)

<figcaption>The new layout above, and the old one below. The pickle says the same in both.</figcaption>
</figure>

## Other things in the box

The ZIP has a few small files more. `version` is the version of the box, and `byteorder` says `little` or `big`. `.data/serialization_id` is a number computed from the content.

If you find a folder `code/` in it, it's a different product: **TorchScript**, a model with its program, in a subset of Python that can run without Python. The `.pt2` files of `torch.export` are ZIPs too, with the graph as JSON. The extension `.pt` promises only that `torch` is somehow involved.

## Summary

A `.pt` file is a ZIP with a pickle and numbered storages. The pickle says for each tensor which storage it uses, where it starts, and with what shape and steps. As it's a pickle, loading it can run anything. PyTorch now allows only a short list of names, unless told otherwise. If you save the weights rather than the model, you need fewer names, and the file stays readable for longer.

PyTorch isn't the only one that reached for its language's own way of storing objects.

## Try it

1. A tensor has the shape (3, 4), the stride (4, 1) and offset 8. Which element of the storage is at row 1, column 2? *(8 + 1×4 + 2×1 = 14.)*
2. List the names that `data.pkl` fetches. Which of them would you allow? *(`torch._utils _rebuild_tensor_v2`, `torch FloatStorage` and `collections OrderedDict`. All three.)*

## Reference

| Member of the ZIP | Holds |
| --- | --- |
| `NAME/data.pkl` | the pickle, of protocol 2 unless asked otherwise |
| `NAME/data/N` | storage N, raw, usually uncompressed and aligned to 64 bytes |
| `NAME/byteorder` | `little` or `big` |
| `NAME/version` | `3` for `torch.save` |
| `NAME/.data/serialization_id` | a number made from the content |
| `NAME/code/…`, `NAME/constants.pkl` | only in TorchScript |

The position of element (i, j) in the storage is offset + i × stride₀ + j × stride₁, in elements rather than bytes. Older files: magic number, protocol version (1001), system information, objects, storage keys, then each storage with its count in front. This follows `torch/serialization.py`, read in December 2026, and files made with PyTorch 2.4.
