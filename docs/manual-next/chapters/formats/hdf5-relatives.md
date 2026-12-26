# Models in HDF5

HDF5 will store anything, and that's a problem. It's like getting an empty filing cabinet. Ten people will sort their papers in eleven ways, and each will be right.

So everyone who stores models in HDF5 has had to say where things go. In this chapter there are two such agreements. One is the old format of Keras, which was *the* way to save a network for some years. The other can store any Python object, and brings back an old acquaintance.

> **The question.** You open an HDF5 file and find groups and datasets. How do you tell what program it belongs to, and which numbers are weights?

You read the notes on the cabinet door: the attributes of the root group.

## Keras, the older format

Keras saved models as `.h5` from its first year until version 3 brought the ZIP of the last chapters. There are still plenty.

```console
$ pparse parse seq-legacy.h5 | grep '^    group' | grep -o '"name", "[^"]*"' 
"name", "model_weights"
"name", "optimizer_weights"
"name", "model_weights/d1"
"name", "model_weights/d2"
"name", "model_weights/top_level_model_weights"
"name", "optimizer_weights/adam"
"name", "model_weights/d1/seq"
"name", "model_weights/d2/seq"
"name", "model_weights/d1/seq/d1"
"name", "model_weights/d2/seq/d2"
```

Two cabinets: `model_weights` for the network, and `optimizer_weights` for the training. Within the first there's a folder for each layer, `d1` and `d2`.

*And the network itself, the layers and their settings?* That's in an attribute. The root group has a note called `model_config`, and the note is a JSON text of 1,733 characters. The whole description of a network is pinned to the cabinet door:

```console
$ xxd -s 2128 -l 64 seq-legacy.h5
00000850: 7b22 636c 6173 735f 6e61 6d65 223a 2022  {"class_name": "
00000860: 5365 7175 656e 7469 616c 222c 2022 636f  Sequential", "co
00000870: 6e66 6967 223a 207b 226e 616d 6522 3a20  nfig": {"name":
00000880: 2273 6571 222c 2022 7472 6169 6e61 626c  "seq", "trainabl
```

If the training was saved too, there's another note, `training_config`.

### Why names are doubled

A weight's full path is `model_weights/d1/seq/d1/kernel`. The layer `d1` is in it twice, once as the folder of the layer and once in the name of the weight. It's a leftover from TensorFlow, where the name of a variable had a path in it. Every group also has a note with the *order* of the weights, `weight_names`. That's because HDF5 lists names alphabetically, and `bias` comes before `kernel`. If you load weights by position, you need the note.

pparse shows the weights with their layer, and in the order of the notes:

```console
$ pparse parse seq-legacy.h5 | grep '^  tensor' | grep '"weight"' | cut -c1-180
  tensor @1:10408+128 = 40003([["name", "seq/d1/kernel"], ["path", "model_weights/d1/seq/d1/kernel"], ["layer", "d1"], ["role", "weight"], ["dtype", "F32"], ["itemsize", 4], ["shap
  tensor @1:10536+16 = 40003([["name", "seq/d1/bias"], ["path", "model_weights/d1/seq/d1/bias"], ["layer", "d1"], ["role", "weight"], ["dtype", "F32"], ["itemsize", 4], ["shape", [
  tensor @1:10552+32 = 40003([["name", "seq/d2/kernel"], ["path", "model_weights/d2/seq/d2/kernel"], ["layer", "d2"], ["role", "weight"], ["dtype", "F32"], ["itemsize", 4], ["shape
  tensor @1:10584+8 = 40003([["name", "seq/d2/bias"], ["path", "model_weights/d2/seq/d2/bias"], ["layer", "d2"], ["role", "weight"], ["dtype", "F32"], ["itemsize", 4], ["shape", [2
```

### The two kinds of `.h5`

`model.save("x.h5")` stores the network and its weights. `model.save_weights("x.h5")` stores only weights: there's no `model_config`, and no folder `model_weights` around them. With such a file alone, you know the numbers and not the network. The files of many language models from TensorFlow, named `tf_model.h5`, are of the second kind.

And then there's `model.weights.h5`, the one inside a `.keras` file. That's a third layout: `layers/dense/vars/0` for the kernel and `vars/1` for the bias. Keras 3 has stopped naming the weights, and numbers them.

> **Rule.** `.h5` is a cabinet and not a model. Look at the notes of the root group first: `layer_names`, `keras_version`, `model_config`.

## Hickle

The name is a joke, and it tells you everything: it's **pickle** with **HDF**. Hickle can store any Python object, as pickle does, and the arrays go into HDF5, where they can be read piece by piece.

<figure>

![A hickle file: an HDF5 file with groups for Python objects and type notes](../../diagrams/pparse/formats/hickle.svg)

<figcaption>Hickle: a dictionary becomes a group, an array becomes a dataset, and a note says what it was.</figcaption>
</figure>

You recognize it by a note at the root: `HICKLE_VERSION`, or in older files `CLASS` with the value `hickle`.

It's a sound idea, with a catch. The notes that say what type an object had are *pickles*. Hickle's own reader has a safe setting that restricts what they may fetch, and it's on by default since version 5. But as you see, a pickle can turn up where you'd least expect it.

## Others in the same cabinet

HDF5 is used far beyond neural networks. MATLAB's newer `.mat` files are HDF5 with 512 bytes in front. NetCDF 4, which stores much of the world's climate data, is HDF5 with an agreement on names. If you find an `.h5` without any of the notes above, it may well be measurements, and somebody's training data.

## Summary

An HDF5 file tells you by its attributes whose it is. In Keras's older format, the network is a JSON text in an attribute, and the weights are datasets in a folder for each layer. A weights-only file lacks the first. Hickle stores Python objects as groups, and hides small pickles in its notes.

HDF5 puts everything into one file, and that has a limit. When a thousand computers are working on one model, they don't want to queue for the same file. The next chapters are about what they do.

## Try it

1. You find an `.h5` whose root has `layer_names` but no `model_config`. What can you say, and what not? *(It has a Keras model's weights, and the layers' names. What the layers do isn't in there.)*

## Reference

| Attribute at the root | Means |
| --- | --- |
| `keras_version`, `backend` | Keras |
| `model_config` | the network, as JSON |
| `training_config` | loss, optimizer and metrics, as JSON |
| `layer_names` | a file with weights only |
| `HICKLE_VERSION`; older: `CLASS` = `hickle` | Hickle |
| `_NCProperties` | NetCDF 4 |
