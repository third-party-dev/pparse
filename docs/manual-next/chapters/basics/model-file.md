# What a model file holds

In 2023 two researchers at Microsoft, Ronen Eldan and Yuanzhi Li, asked how small a language model could be and
still tell a sensible story. They had a large model write millions of very short tales, using only words that a
three- or four-year-old would understand, and trained small models on nothing else. The small models turned
out to be charming. They wrote about lost balls and helpful birds, and the endings mostly followed from the
beginnings.

One of the smallest models trained on those stories is a file called `stories260K.gguf`. It takes up less room
than a single photo from a phone. Yet somewhere in there is a feeling for what usually happens to a girl who
finds a box in the garden. That makes it a good first patient, because everything a large model needs is
present, in a size you can look through in an afternoon.

> **The question.** What has to be in a file for it to be a model? And if two files hold the same model, why
> can one of them be missing half of what the other has?

## A recipe has three parts

Think of a recipe card. There's a list of ingredients with exact amounts. There are the steps: fold this into that,
then bake. And there are the notes around the edges: serves four, grandmother's version, use the
small tin.

A model comes apart in the same three ways.

**Weights** are the amounts. They're the numbers that training adjusted, thousands or billions of them, and they make up nearly
all of the file. **The graph** is the method: which numbers are multiplied with which, in what order,
and what happens to the result. **Metadata** is what's scribbled around the edges, such as the name of the model, the
words it knows and the settings it was built with.

The comparison breaks in one place, and it's worth knowing where. You can guess at a recipe
from its ingredients, since flour, butter and sugar suggest a short list of outcomes. You can't taste a weight. A
list of a million numbers without the method and the notes tells you almost nothing about
what it does.

## Three cards, three files

So let's see which parts are actually there. The commands in this section come from yannt, and they
each ask a file for one thing. Here are the weights in the little storyteller:

```console
$ yannt stories260K.gguf --want mlmodel:tensors --format table | head -7
NAME                      TYPE  SHAPE      PARAMETERS  ROLE
token_embd.weight         F32   [512, 64]      32,768  stored
output_norm.weight        F32   [64]               64  stored
output.weight             F32   [512, 64]      32,768  stored
blk.0.attn_q.weight       F32   [64, 64]        4,096  stored
blk.0.attn_k.weight       F32   [32, 64]        2,048  stored
blk.0.attn_v.weight       F32   [32, 64]        2,048  stored
$ yannt stories260K.gguf --want mlmodel:tensors --format table | tail -1
48 tensors, 48 with data: 292,800 parameters, 1,171,200 bytes
```

The numbers are kept in named groups called **tensors**, which a later chapter takes apart. For
now, read the last line: 292,800 parameters at four bytes each make 1,171,200 bytes. The file is
1,185,376 bytes long, so nearly 99% of it is weights.

The rest is mostly notes. This model knows 512 pieces of words, and they're in the file too:

```console
$ pparse get 'stories260K.gguf#ns+gguf:/tokenizer.ggml.tokens' | sed -n '270,276p'
    string @1:3789+5 = "▁to"
    string @1:3802+4 = "▁b"
    string @1:3814+6 = "▁and"
    string @1:3828+4 = "▁h"
    string @1:3840+2 = "in"
    string @1:3850+4 = "▁f"
    string @1:3862+5 = "▁wa"
```

*And the method?* Ask for the graph, and you get a refusal:

```console
$ yannt stories260K.gguf --want mlmodel:graph --format table
unsupported: GGUF files have no graph
```

It isn't damaged. A GGUF file never has the graph. It carries a note saying which kind of model this is, and the
program that runs it already knows how such a model is wired. It's a card that says "sponge cake, usual method".

Now take a file that was made for a different purpose. `bert.onnx` holds a small language model of another design,
in a format invented to move models between programs that don't know each other:

```console
$ yannt bert.onnx --want mlmodel:graph --format table | head -8 | cut -c1-60
graph main_graph (main_graph): 590 nodes, 681 edges
NODE   OPERATOR    IN
in0    (input)
in1    (input)
in2    (input)
op0    Identity    embeddings.LayerNorm.bias*
op1    Identity    embeddings.LayerNorm.weight*
op2    Identity    embeddings.LayerNorm.bias*
```

This one spells out all 590 steps, because it can't assume that anyone knows the usual method.

## Why the half-empty files won

You might expect the complete file to be the better one, and for some jobs it is. A phone app that has to run
whatever model it's given needs the steps.

Most models that people pass around leave them out, though. The people who publish a model publish its code as well, and
the code is the method, in a form that can be read, changed and trained further. Writing the steps into the
file as well would mean keeping two copies in agreement. So the file holds what code can't: the numbers.

That leaves you with a rough map, and it will hold for most of this book:

| If the file was made to ... | it usually holds | Examples |
| --- | --- | --- |
| store or share what was trained | weights, a few notes | Safetensors, PyTorch, NumPy |
| run in one program that knows the design | weights, many notes | GGUF |
| run anywhere | weights, notes and graph | ONNX, TensorFlow Lite |
| run on one kind of chip | instructions for that chip, weights rearranged to suit it | TensorRT, Huawei OM |

The last row is the strange one. There the recipe has been cooked into ready meals, and recovering the original
card is detective work. Part 3 ends with those.

> **Aside.** People say "the model" for all of these, and also for the idea behind it, the company's product and the
> website. In this book a model file is a file. What it means to run it belongs to other books.

## Summary

A model is weights, a graph and metadata. Weights are nearly always there and nearly all of the bytes. The graph
is there when the file has to stand on its own, and missing when some program is expected to know it.
Two files can hold the same model and differ in everything except the numbers.

Those numbers are the part everyone wants, and so far they've been printed politely in columns by
a tool. The next chapter takes the tool away.

## Try it

1. A colleague sends you a Safetensors file and nothing else. What can you say about the model, and what would you ask for?
   *(Names, types and shapes of the tensors. Ask for the code or at least the configuration.)*
2. A file has 7 billion parameters in 16-bit numbers. About how large is it? And with 4 bits each? *(14 GB and 3.5 GB.)*
