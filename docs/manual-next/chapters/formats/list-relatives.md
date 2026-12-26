# More lists, then numbers

Zoologists put the elephant and the hyrax side by side. The hyrax is a furry thing of the size of a rabbit, and nobody would guess. But look at the teeth and the feet, and there it is.

File formats have relatives like that. They don't share a name, a maker or an extension. They share a plan. Once you know what to look for, you'll recognize a list with numbers behind it in almost any costume. Here are two that wear quite different ones: a file from a game engine, and a whole folder.

> **The question.** What stays the same when somebody else has the same idea, and what do you have to find out anew?

## Barracuda

Unity makes a game engine, and games have characters that should behave cleverly. Between about 2019 and 2023, the neural networks for that were run by a component called Barracuda. Its files end in `.nn`. The well-known examples are from Unity's own demonstrations, where small blue cubes learn to balance a ball.

<figure>

![A Barracuda file: version, inputs, outputs, memories, layers, weights, trailer](../../diagrams/pparse/formats/barracuda.svg)

<figcaption>The list of a Barracuda file is a list of layers, and each layer lists its own tensors.</figcaption>
</figure>

**The same:** a description first, one block of weights after it, little-endian.

**Different:** The list isn't of tensors but of *layers*, each with its settings, its inputs and the tensors it owns. So this format has a graph, which neither Safetensors nor GGUF does.

**What to watch for:**

- There's no signature. The file starts with its version as an eight-byte number, such as 16 or 20. Plenty of other files start with a small number too, so the extension has to help.
- Offsets count *elements*, not bytes. For 32-bit floats, you multiply by four.
- Nothing says where the weights begin. They begin where the list of layers ends, so you have to read all of it.

This layout is from Unity's source code and one public sample, so treat the rarer fields with some caution.

## A Hugging Face model folder

The second relative isn't a file at all. When people say "I downloaded a model from Hugging Face", what they have is a folder:

<figure>

![A model folder: config.json, an index, shards and tokenizer files](../../diagrams/pparse/formats/transformers.svg)

<figcaption>The same plan, spread over a folder. The list is one file, and the numbers are several others.</figcaption>
</figure>

If you squint, it's a GGUF file that was taken apart. The settings are in `config.json`. The vocabulary is in `tokenizer.json`. The list of tensors is in an index, and the numbers are in the shards.

*Why take it apart?* Because it's convenient for the people who make models. You can open the configuration in a text editor and change a line. You can fix the vocabulary without uploading 30 GB again. A folder is a pleasant thing to work on, and a single file is a pleasant thing to hand over. Most formats lean one way or the other.

Here's what each part is for:

| File | Holds |
| --- | --- |
| `config.json` | the architecture by name, and its sizes |
| `generation_config.json` | how to pick words when writing text |
| `model.safetensors` | the weights, if they fit in one file |
| `model-00001-of-00005.safetensors` ... | the weights, if they don't |
| `model.safetensors.index.json` | which tensor is in which of those |
| `tokenizer.json`, `tokenizer_config.json` | the vocabulary and how to use it |
| `*.py` | sometimes: code that the model needs |

Take the last row seriously. A folder full of Safetensors is harmless to load, but one with Python files in it is a program. The library only runs them if you say `trust_remote_code=True`. The name of that option is the best documentation it could have.

The index is a small JSON file, and pparse follows it to the right shard:

```console
$ pparse parse model.safetensors.index.json | grep -E '^ *(node|weight|tensor|entry)' | cut -c1-110
node @1:0+129 = 40003([["tensor_count", 2], ["shard_count", 2], ["metadata", 40003([["total_size", 2]])]])
$ pparse get 'model.safetensors.index.json#ns+safetensors-index:/b' | cut -c1-60
tensor @2:64+1 = 40003([["name", "b"], ["dtype", "I8"], ["sh
```

Like any list, it can be wrong. It may name a shard that isn't there, or a tensor that isn't in the shard. The total size in it is written by the program that did the splitting, and nothing keeps it up to date.

> **Rule.** An index is a second opinion about where things are. If it disagrees with the files, believe the files.

## How to spot the next one

If you meet an unknown file and suspect this plan, ask three things. Where does the list end? Do the offsets count from the start of the file, or from the end of the list? Do they count bytes or elements? Those three account for nearly all the differences within the family.

## Summary

Barracuda lists layers instead of tensors, and counts elements instead of bytes. A model folder splits the same plan over several files, so that each can be changed alone. The plan stays: read the list, do a sum, and jump.

In all of these, the list and the numbers are made for programs. The next family has a different idea: write the list as *text*, so that people can read it, and put the numbers in a file next door.

## Try it

1. A Barracuda tensor has the offset 192 and the length 16, in 32-bit floats. The weights begin at 5,000. Which bytes are they? *(5,768 to 5,831.)*
2. Open the `config.json` of any model on Hugging Face. Which of its entries can you check against the shapes of the tensors?
