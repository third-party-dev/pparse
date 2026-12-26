# More messages with numbers

Caffe, one of the first frameworks that everyone in computer vision used, was written by Yangqing Jia as a graduate student at Berkeley. The networks needed a file format, and there was more interesting work to do than inventing one. So Jia took Protocol Buffers, wrote down a schema, and went back to work.

It was such a sensible decision that nearly everybody made it again afterwards. This chapter visits a dozen formats, and each is a protobuf message with its own instructions. You know how to read every one of them already. What's left are the differences, and there are only three questions.

> **The question.** For any format that's built on protobuf: where's the graph, where are the weights, and how do you know which format it is?

## Caffe and Caffe2: where it began

A Caffe model comes as a `.prototxt` and a `.caffemodel`. They're the same message twice, once as text and once in binary, and only the binary one has weights in it. Each layer carries its own.

<figure>

![A Caffe model: layers, each with settings and weights](../../diagrams/pparse/formats/caffe.svg)

<figcaption>Caffe: there's no central list of weights. They live with their layers.</figcaption>
</figure>

Caffe is over ten years old, and its files show rings, like a tree. The layers are in field 100 in current files. Older ones have them in field 2, in a different form, and the oldest in yet another form within that. A reader has to know all three.

Caffe2 had a neat idea: weights are operations. There are two networks. The first, `init_net`, consists only of steps like "fill `conv1_w` with these numbers". You run it once. Then you run `predict_net` as often as you like.

<figure>

![A Caffe2 model: one message with the operators, one that fills in the weights](../../diagrams/pparse/formats/caffe2.svg)

<figcaption>Caffe2: one program to set the table, and another to eat.</figcaption>
</figure>

## TensorFlow: one word for five things

If someone sends you "a TensorFlow model", ask which kind. A `.pb` may be a *frozen graph*, where every weight is a node of type `Const` in the graph itself. Or it's `saved_model.pb`, which lies in a folder and has only the graph, while the weights are next door in `variables/`.

<figure>

![TensorFlow's SavedModel folder and its files of variables](../../diagrams/pparse/formats/tf.svg)

<figcaption>A SavedModel is a folder. The message has the graph. The variables are kept in a small database.</figcaption>
</figure>

That small database isn't protobuf at all, and it gets a chapter of its own.

## Core ML: a message in a parcel

Apple's `.mlmodel` was a single message in the beginning. That got too large, so there's now an `.mlpackage`, a folder with the message and a separate file for the weights.

<figure>

![A Core ML package: a manifest, a protobuf message and a file of aligned weights](../../diagrams/pparse/formats/coreml.svg)

<figcaption>Core ML: the message points to a label in the weight file, and the label points to the numbers.</figcaption>
</figure>

In front of each block in `weight.bin` is a label of 64 bytes that starts with `DEADBEEF`. Programmers have been fond of numbers that spell words in hex for a very long time. Here it has a serious use: if you follow an offset and don't find dead beef, you've gone wrong.

## MindIR and Paddle: two big ones from China

**MindIR** is the format of Huawei's MindSpore, and it resembles ONNX so closely that you can use the last chapter as a manual for it. Only the numbers of the fields differ.

<figure>

![A MindIR model, laid out much like ONNX](../../diagrams/pparse/formats/mindir.svg)

<figcaption>MindIR: weights are called parameters. Otherwise, make yourself at home.</figcaption>
</figure>

**PaddlePaddle** is Baidu's framework. It splits the program (`.pdmodel`) from the weights (`.pdiparams`), and there's a trap. The file of weights has records with a type and a shape, but no names.

<figure>

![A PaddlePaddle model: the program as a message, and a file of tensor records without names](../../diagrams/pparse/formats/paddle.svg)

<figcaption>Paddle: sort the names of the variables in the program. Then the first name goes with the first record.</figcaption>
</figure>

You need to know that rule, because nothing in either file tells you about it. Get the order wrong, and tensors of the same shape are swapped without a sound.

For phones there's Paddle Lite, with files ending in `.nb`. The parts are the same, packed with a different tool that you'll meet in the next chapter.

<figure>

![A Paddle Lite file: a header, the program, and a record for each parameter](../../diagrams/pparse/formats/paddle-lite.svg)

<figcaption>Paddle Lite: a header in front, and names inside the records this time.</figcaption>
</figure>

## CNTK and BigDL: outgrowing the message

**CNTK** was Microsoft's framework before it joined in with ONNX. Its second version stores one big dictionary. When a model got too large for a message, CNTK put four letters and a length in front, the message after that, and the raw numbers at the end. The letters are `CNTK` backwards, which tells you which end the writer started from.

<figure>

![CNTK models: version 2 with a message and values behind it, and the older version 1](../../diagrams/pparse/formats/cntk.svg)

<figcaption>CNTK: the first version was a different format altogether, with section names in 16-bit letters.</figcaption>
</figure>

**BigDL**, from Intel, has modules within modules, and refers to its weights by number. All of the numbers are in a single entry called `global_storage`. In our sample, that one entry is 95% of the file.

<figure>

![A BigDL model: sub-modules, settings and one large storage of weights](../../diagrams/pparse/formats/bigdl.svg)

<figcaption>BigDL: modules say "tensor 12", and the storage has tensor 12.</figcaption>
</figure>

## UFF, Vitis AI and SnapML: for special machines

**UFF** was NVIDIA's way of getting models into TensorRT before ONNX took over that job. NVIDIA has given it up. You'll find it in older projects.

<figure>

![A UFF model: graphs whose nodes refer to named data](../../diagrams/pparse/formats/uff.svg)

<figcaption>UFF: nodes mention a piece of data by name, and it's in a list at the end.</figcaption>
</figure>

**Vitis AI** is for AMD's (once Xilinx's) programmable chips. Its `.xmodel` has a graph, and in it a tree of parts: this part runs on the processor, and that one on the accelerator. For the latter, the file contains finished machine code, in an ordinary field of the message.

<figure>

![A Vitis AI model: operators, and a tree of subgraphs with compiled code](../../diagrams/pparse/formats/xmodel.svg)

<figcaption>Vitis AI: a graph that brings along its own translation.</figcaption>
</figure>

**SnapML** is for the lenses in Snapchat that give you dog ears. There's no published schema. What's known was found out by looking at files, with the method from the last chapter: read the structure, and guess the meaning.

<figure>

![A SnapML model: one entry for each node, with layer and weights](../../diagrams/pparse/formats/snapml.svg)

<figcaption>SnapML: field names in this picture are guesses, and good ones. The layout is certain.</figcaption>
</figure>

## SentencePiece: a dictionary, not a network

This one isn't a network, but you'll find it next to a great many of them, as `tokenizer.model`. A language model doesn't see letters. It sees numbers, each of which stands for a piece of a word. SentencePiece holds that table.

<figure>

![A SentencePiece file: a list of pieces, settings, and a map of characters](../../diagrams/pparse/formats/sentencepiece.svg)

<figcaption>SentencePiece: a piece's number isn't written down. It's its position in the list.</figcaption>
</figure>

```console
$ pparse get 'tokenizer.model#ns+sentencepiece:/pieces/3'
object @1:47+13
  member = "piece"
    string @1:49+6 = "▁the"
  member = "score"
    float = -3.25_2
```

The odd character in front of `the` stands for a space. The score says how common the piece is, more or less: closer to zero is more common.

## Which one is it?

None of these has a signature, and `.pb` and `.model` are claimed by half of them. But the numbers of the fields are a kind of handwriting. A message whose field 7 is a big nested thing and whose field 8 is tiny looks like ONNX. A big field 100, again and again, can only be Caffe. The surest sign is a word that only one of them would use.

| Format | Graph in | Weights in |
| --- | --- | --- |
| Caffe | field 100 (old: 2) | each layer |
| Caffe2 | `predict_net` | operations of `init_net` |
| TensorFlow, frozen | nodes, field 1 | nodes of type `Const` |
| TensorFlow, SavedModel | `saved_model.pb` | `variables/` |
| Core ML | the message | the message, or `weight.bin` |
| MindIR | field 7 | the graph's parameters |
| Paddle | `.pdmodel` | `.pdiparams`, in order of the sorted names |
| CNTK | a dictionary | the same, or behind the message |
| BigDL | nested modules | `global_storage` |
| UFF | field 4 | named data, field 5 |
| Vitis AI | field 5 | nodes of type `const` |
| SnapML | field 10 | each layer |

## Summary

One encoding serves a dozen formats. The graph is a list of nodes in all of them. The weights are with their layers, or in a list, or in nodes that pretend to be operations, or in a second file. To tell them apart, look at which field numbers are used and what words appear.

Protobuf has a weakness that matters on small devices: you have to go through it all before you can use any of it. People who write games find that intolerable.

## Try it

1. Which of the formats in the table would you expect to break first at 2 GB, and which have a way around it? *(Those with weights in the message: Caffe, frozen TensorFlow, SnapML, BigDL without a weight file. Core ML, CNTK, Paddle and SavedModel put them elsewhere.)*
2. What's the number of the piece `<s>` in `tokenizer.model`? *(1: it's the second in the list.)*
