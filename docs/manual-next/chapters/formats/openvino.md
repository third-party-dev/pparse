# OpenVINO

According to a story that IKEA likes to tell, a young employee named Gillis Lundgren was trying to get a table into a car after a photo shoot in the 1950s. It didn't fit. So off came the legs. They were laid flat beside the top, and an industry was born.

Historians of furniture will tell you that flat packs are older than that. But everyone who has ever sat on the floor among wooden boards knows the result: a booklet with drawings, and a bag of parts. The booklet has no parts in it. The bag doesn't say what it's for. Neither is any use without the other.

There's a whole family of model formats like that, and OpenVINO is a good one to start with. Intel released it in 2018, to make trained networks run fast on its processors. A model is two files, `model.xml` and `model.bin`. The first is a booklet, and the second is a bag of numbers.

> **The question.** The weights are in a file with no names, no sizes and no structure at all. How do you find the ones you want, and what do you do when the booklet is lost?

## The bag

Our toy network takes two numbers, multiplies them by `w` and adds `b`. This is its entire `.bin`:

```console
$ xxd -g4 -e toy.bin
00000000: 40000000 3f000000 3f800000           ...@...?...?
```

That's twelve bytes, with no signature and no header. You can see from the `3f` and `40` that there are probably floats in here. Which one is `b`? You can't tell. Nothing in the file even says that there *is* a `b`.

## The booklet

The other file is text, and you can open it in any editor. It lists the parts first, one `<layer>` for each. Here are two of them:

```console
$ sed -n '4,11p' toy.xml
    <layer id="0" name="x" type="Parameter" version="opset1">
      <data shape="1,2" element_type="f32" />
      <output><port id="0" precision="FP32"><dim>1</dim><dim>2</dim></port></output>
    </layer>
    <layer id="1" name="w" type="Const" version="opset1">
      <data element_type="f32" shape="1,2" offset="0" size="8" />
      <output><port id="0" precision="FP32"><dim>1</dim><dim>2</dim></port></output>
    </layer>
```

`x` is a parameter, which means that it comes from outside. `w` is a constant, and for that there's a line that points into the bag: *32-bit floats, shape 1 by 2, starting at byte 0, 8 bytes*. All four facts are there again.

After the parts comes the assembly. Each `<edge>` is a connection from one layer to another:

```console
$ grep '<edge ' toy.xml
    <edge from-layer="0" from-port="0" to-layer="2" to-port="0" />
    <edge from-layer="1" from-port="0" to-layer="2" to-port="1" />
    <edge from-layer="2" from-port="2" to-layer="4" to-port="0" />
    <edge from-layer="3" from-port="0" to-layer="4" to-port="1" />
    <edge from-layer="4" from-port="2" to-layer="5" to-port="0" />
```

Layer 0 is `x` and layer 1 is `w`. Both go into layer 2, which multiplies. The result goes to layer 4 together with layer 3, and so on until `y`. The **ports** are the places on a layer where something can be plugged in, numbered so that the first input doesn't get mixed up with the second.

With this you can draw the network on a napkin:

```text
x ──┐
    ├─ Multiply ──┐
w ──┘             ├─ Add ── y
b ────────────────┘
```

Neither Safetensors nor GGUF could have told you that.

## Putting them together

Python has a reader for XML, so this takes few lines:

```python
# read_ir.py
import struct
import xml.etree.ElementTree as ET

parts = open("toy.bin", "rb").read()
for layer in ET.parse("toy.xml").iter("layer"):
    if layer.get("type") == "Const":
        data = layer.find("data")
        offset, size = int(data.get("offset")), int(data.get("size"))
        values = struct.unpack(f"<{size // 4}f", parts[offset:offset + size])
        print(layer.get("name"), data.get("shape"), values)
```

```console
$ python3 read_ir.py
w 1,2 (2.0, 0.5)
b 1 (1.0,)
```

## The map

<figure>

![An OpenVINO model: an XML file with layers and edges, pointing into a file of weights](../../diagrams/pparse/formats/openvino.svg)

<figcaption>The booklet points into the bag. Nothing points back.</figcaption>
</figure>

## Why two files?

For the people who work on it, text is a joy. You can search it, compare two versions of it, and mail a colleague the four lines that look wrong. You can fix a mistake with an editor. Nobody ever fixed a mistake in a GGUF file with an editor.

Weights as text would be miserable, though. The number 0.1 takes four bytes as a float and up to eleven as text, and all of them must be translated one by one on loading. So each half gets the form that suits it.

The price is that there are two files. They can be separated in an email, mismatched after an update, or renamed one without the other.

## What goes wrong

**The bag from the wrong kit.** Nothing in `toy.bin` says which `toy.xml` it belongs to. If the two are from different versions of a model but have the same shapes, everything loads, and the answers are wrong. The only check at hand is a weak one: the largest offset plus size in the XML shouldn't go past the end of the `.bin`, and there shouldn't be much left over.

**The booklet is lost.** Then what's left is a row of numbers. You can still learn something by looking at them. Where the values suddenly change their character, a new tensor probably begins. A batch of positive numbers around 1 is probably from a normalization layer. It's detective work, and there's a chapter about that kind of work later on.

**`.bin` means nothing.** At least a dozen formats use this extension, among them PyTorch, ncnn and Core ML. It says "here are some bytes", which one had suspected.

> **Rule.** When a model comes in several files, treat them as one thing. Move them together, and note a checksum of each.

> **Aside.** OpenVINO can also save a model that's already been prepared for one processor, as a compiled "blob". Inside some of these there's an XML and a block of constants again: the same kit, packed in another box.

## Summary

An OpenVINO model is a text file that lists the layers, their connections, and for each constant the type, the shape and the place in a second file. The second file is only numbers. Together they're a complete model, with its graph. Alone, the text tells you everything but the values, and the numbers tell you almost nothing.

Many others had this idea, and it's instructive to see what they left out of the booklet.

## Try it

1. Add 1.0 to the bias by editing `toy.xml` alone. *(You can't. You could only point it at another number that happens to be in the `.bin`. For example, `offset="0"` makes it 2.0.)*
2. Two `<data>` lines have the same `offset`. Is that a mistake? *(Not necessarily. Two constants with the same contents may be stored once.)*

## Reference

| In the `.xml` | Is |
| --- | --- |
| `<net name version>` | the network; `version` is 10 or 11 in current files |
| `<layer id name type version>` | one operation; `version` names the set of operations it's from |
| `<data ...>` | the settings of the layer. For a `Const`: `element_type`, `shape`, `offset`, `size`, in bytes |
| `<port id>` with `<dim>` | an input or output and its shape |
| `<edge from-layer from-port to-layer to-port>` | a connection |
| `<rt_info>` | notes, such as how the model was converted |

The `.bin` has the constants one after another, little-endian, each at a multiple of its element size. The layers aren't necessarily in the order in which they run. This follows OpenVINO's source code and documentation, read in December 2026, and one public model. The toy was written by hand in the same layout.
