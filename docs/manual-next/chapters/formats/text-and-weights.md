# More text and weights

Joseph Redmon, who wrote the object detector YOLO and the small framework under it, published the code with a license that begins: THIS SOFTWARE LICENSE IS PROVIDED "ALL CAPS" SO THAT YOU KNOW IT IS SUPER SERIOUS. It has three points. The code is public domain. Do whatever you want with it. "Stop emailing me about it!"

You can feel the same impatience with ceremony in the framework's file format, and it's a pleasure to read for that reason. This chapter goes through eight formats that split a model into text and numbers, as OpenVINO does. Each of them has left something out of the text. What it left out is the thing you'll need to know.

> **The question.** If the text doesn't say where in the second file a weight is, how do you find it?

## Darknet: count it yourself

Redmon's framework is called Darknet. A model is a `.cfg` and a `.weights`. This is a complete network with two layers:

```console
$ cat toy.cfg
[net]
width=8
height=8
channels=3

[convolutional]
filters=2
size=3
stride=1

[convolutional]
filters=1
size=1
stride=1
```

There isn't a single offset in it. There aren't even names. So where are the weights of the second layer?

You work it out. The first layer has 2 filters of size 3 × 3, and the picture that goes in has 3 channels. That makes 2 × 3 × 3 × 3 = 54 weights. In front of them are the biases, one for each filter, which makes 56 numbers. So the second layer begins 56 floats after the first. It gets the 2 channels that the first one puts out, so it has 1 × 2 × 1 × 1 = 2 weights and a bias. That's 59 numbers in all, and in front of them there's a header of 20 bytes:

```console
$ echo $((20 + 59 * 4)); stat -c %s toy.weights
256
256
```

It fits exactly. That's more than reassuring. It's the only check there is, and it's a good one: with one wrong setting in the `.cfg`, the sum would be off.

<figure>

![A Darknet model: sections of the .cfg above, layers of numbers below](../../diagrams/pparse/formats/darknet.svg)

<figcaption>Where a layer begins can only be known by adding up all the layers in front of it.</figcaption>
</figure>

The header has one charming detail. After the version there's a counter called `seen`, the number of pictures the network had looked at when it was saved:

```console
$ python3 -c "import struct; print(struct.unpack('<3iQ', open('toy.weights', 'rb').read(20)))"
(0, 2, 0, 64000)
```

Our toy claims to have seen 64,000. In a real file, this number tells you how long somebody trained.

> **Story. The one who left.** In February 2020, Redmon announced on Twitter the end of all work on computer vision. The work itself had been a joy, but "the military applications and privacy concerns eventually became impossible to ignore." Others carried on, and there are more than ten versions of YOLO today. The detector in this book's examples is one of its descendants.

## ncnn and TNN: in the order of appearance

Both come from Tencent and are made for phones. ncnn's text begins with the seven characters `7767517` on a line of their own, and they mark it as an ncnn file. (There's also a binary form of the text. It holds the same number in four bytes, `dd 85 76 00`.) Then there's a line with two counts, and a line for each layer.

<figure>

![An ncnn model: a text file with one line per layer, and a file of weights](../../diagrams/pparse/formats/ncnn.svg)

<figcaption>ncnn: the settings of each layer decide how many numbers it takes from the second file.</figcaption>
</figure>

The settings on those lines are numbered instead of named, as in `0=64 1=3`. For a convolution, setting 0 is the number of filters and 1 is their size. You can't guess that. It's in the source code of each layer.

The weights come in the order of the layers. Some of them have a tag of four bytes in front, which says whether the numbers are 32-bit or 16-bit floats or something smaller. So here you need both: the text to know what's coming, and the tag to know how it was packed.

TNN's `.tnnproto` looks alike, except that every line is in quotation marks and ends in a comma. It looks as if it had been cut out of a C program, or was meant to be pasted into one.

<figure>

![A TNN model: a text file, and a second file with a resource for each layer](../../diagrams/pparse/formats/tnn.svg)

<figcaption>TNN gives each layer's weights a small header with a name, so you can check that you're still in step.</figcaption>
</figure>

Despite the name, a `.tnnproto` has nothing to do with Protocol Buffers.

## Espresso and Acuity: numbers with a number

Espresso is what you find when you open a compiled Core ML model on an Apple device. The network is JSON. The weights file starts with a table: the number of each blob, and its size.

<figure>

![Apple's Espresso files: a network in JSON, and weights with a table of sizes](../../diagrams/pparse/formats/espresso.svg)

<figcaption>Espresso: a layer says "blob 17", and the table leads to it.</figcaption>
</figure>

The table has sizes but no offsets. Blob 17 begins after the sizes of blobs 0 to 16, so you add them up. It also doesn't give the type. A blob of 8,000 bytes could be 2,000 floats or 8,000 small integers, and only the layer that uses it knows.

Acuity is the format of tools for the neural processors of VeriSilicon, which are built into many small devices. Its JSON describes the network clearly. The layout of its `.data` file isn't published.

<figure>

![An Acuity model: a JSON file of layers and a data file that isn't documented](../../diagrams/pparse/formats/acuity.svg)

<figcaption>Acuity: the graph is readable. The hatched part is an honest "don't know".</figcaption>
</figure>

## MXNet and TVM: names at last

MXNet was backed by Amazon for some years, until it was retired in 2023. It writes the network as `model-symbol.json` and the weights as `model-0000.params`. The digits count the rounds of training.

<figure>

![An MXNet model: a JSON graph, and arrays followed by their names](../../diagrams/pparse/formats/mxnet.svg)

<figcaption>MXNet: each array has its own small header with a shape. The names come at the very end.</figcaption>
</figure>

Here the second file has everything in it: types, shapes and names. But they're in an odd order. All of the arrays come first, and then all of the names, so you have to walk past every array to learn what the first one was called. They match by position. The first name belongs to the first array.

TVM, a compiler for models, was started by some of the same people, and it shows. It has a graph in JSON and a `.params` with names and arrays, this time names first.

<figure>

![A TVM model: a params file with names, then arrays, each with a header](../../diagrams/pparse/formats/tvm.svg)

<figcaption>TVM's params file. There's a third part, a library of compiled code, that does the computing.</figcaption>
</figure>

## QNN: the weights are an archive

Qualcomm's converter writes a `_net.json` with the network, and a `.bin` with the weights. This time the `.bin` isn't anonymous. It's a tar archive, with one file for each tensor.

<figure>

![A QNN model: a JSON network and a tar archive of raw tensors](../../diagrams/pparse/formats/qnn.svg)

<figcaption>QNN: every tensor is a file in a tar, named after the tensor.</figcaption>
</figure>

So the names and sizes come for free, from a format of 1979. Only the type and the shape are left for the JSON. There's something to be said for not inventing things.

## Side by side

Here's the answer to the question at the beginning. To find a weight in the second file:

| Format | You need | From |
| --- | --- | --- |
| OpenVINO | the offset | the text |
| Darknet | the sizes of all layers in front of it | arithmetic on the text |
| ncnn | the same, and the tag in front of it | the text and the numbers |
| TNN | the headers of the layers in front of it | the numbers |
| Espresso | the sizes of the blobs in front of it | a table in front of the numbers |
| MXNet, TVM | a walk over all arrays | the numbers |
| QNN | the name | the archive |
| Acuity | not published | |

Reading down the list, the second file grows more talkative. At the top it's a bag of parts. At the bottom it's nearly a format of its own.

> **Rule.** When a file doesn't say how long its parts are, add them up from what you know, and see whether you land exactly on the end. Landing exactly is strong evidence. Missing by a little means that one assumption is wrong.

## Summary

These formats agree about the text and disagree about how much the second file says for itself. The less it says, the more you have to compute. The sum over all layers is both the way to find things and the best check that you've understood them.

Text has carried us this far. The next family gives up on it. It wants something as compact as numbers, as flexible as text, and able to change over the years without breaking. It was invented for a search engine.

## Try it

1. In `toy.cfg`, change the second layer to `filters=4`. How long must `toy.weights` be? *(4 biases and 4 × 2 weights are 12 numbers, so 20 + (56 + 12) × 4 = 292 bytes.)*
2. An MXNet file is cut off in the middle. Which of the arrays can still be read, and what's missing even for those? *(All before the cut, with type and shape. Their names were at the end.)*
