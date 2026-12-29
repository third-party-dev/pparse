# More models in archives

Twelve more formats that you'll meet around models, most of them an archive or a folder: Keras, Deeplearning4j, ML.NET, MediaPipe, Qualcomm's DLC, NNabla, NNEF, NNR, 7z, RAR, cpio and APK. This chapter says how you tell them apart, and what's in each.

> **The question.** If a file starts with `PK`, how do you find out what it really is?

You look at the names of the members. This is the list to compare with:

| If you find | It's probably |
| --- | --- |
| `NAME/data.pkl` and `NAME/data/0` | PyTorch |
| `config.json`, `metadata.json`, `model.weights.h5` | Keras |
| `configuration.json`, `coefficients.bin` | Deeplearning4j |
| `…/Model.key` | ML.NET |
| `….tflite` members | MediaPipe |
| `model`, `model.params`, `dlc.metadata` | Qualcomm DLC |
| `nnp_version.txt`, `network.nntxt` | NNabla |
| only `….npy` members | NumPy's `.npz` |
| `AndroidManifest.xml` | an Android package |
| `word/document.xml` | somebody's thesis |

## Keras

**Keras** has two formats, and this is the newer one, `.keras`. It's an exemplary case. There's one file for each kind of thing:

```console
$ python3 -m zipfile -l seq.keras | cut -c1-20,67-
File Name                    Size
metadata.json                  64
config.json                  2722
model.weights.h5            18408
$ unzip -p seq.keras 'meta*'
{"keras_version": "3.16.0", "date_saved": "2026-12-15@22:17:59"}
```

`config.json` has the layers with all their settings. The weights are in `model.weights.h5`, which is an HDF5 file. That's a format with a chapter to itself, right after this one.

<figure>

![A Keras file: a ZIP with metadata, configuration and an HDF5 file with the weights](../../diagrams/pparse/formats/keras.svg)

<figcaption>Keras: two texts and an HDF5 file in a ZIP.</figcaption>
</figure>

The members are stored and not deflated. So the HDF5 file is there in one piece, and pparse finds a tensor within a file within a file at its position in the outermost:

```console
$ pparse parse seq.keras | grep '"d1/' | cut -c1-150
  tensor @1:12076+128 = 40003([["name", "d1/0"], ["path", "layers/dense/vars/0"], ["layer", "d1"], ["role", "weight"], ["dtype", "F32"], ["itemsize",
  tensor @1:12804+16 = 40003([["name", "d1/1"], ["path", "layers/dense/vars/1"], ["layer", "d1"], ["role", "weight"], ["dtype", "F32"], ["itemsize", 4
```

A Keras model may contain a `Lambda` layer, which is a bit of Python written by the user. In the file, that's a piece of a program. Keras by default refuses to load it, for reasons you know from the chapter on pickles.

## Deeplearning4j

**Deeplearning4j** is for Java. The description is JSON, and the weights are *one single row* of numbers for the whole network, all layers one after another.

<figure>

![A Deeplearning4j ZIP: configuration as JSON and one long vector of parameters](../../diagrams/pparse/formats/dl4j.svg)

<figcaption>Deeplearning4j: the file doesn't say where a layer's weights start. You work it out from the sizes in the JSON.</figcaption>
</figure>

It's as if a shop had sent you one long roll of cloth, with a list of the patterns. The numbers are big-endian, as is the custom with Java. Take that for a warning: with the wrong byte order, you'd get weights that look like noise, and no error.

## ML.NET

**ML.NET** is Microsoft's library for C#. A model is a chain of steps (clean this column, turn that one into numbers, then the trees), and each step has a folder of its own with a `Model.key`.

<figure>

![An ML.NET ZIP: a stream called Model.key for each step](../../diagrams/pparse/formats/mlnet.svg)

<figcaption>ML.NET: the stream begins with ML MODEL and ends with LEDOM LM.</figcaption>
</figure>

Look at the end marker. It's the signature backwards. That's charming, and it's useful too: if the last bytes are right, nothing has been cut off.

## MediaPipe

A **MediaPipe** task bundle does a whole job, such as finding the points of a face in a picture. That takes more than one network: the first finds the face, the second the points. So a `.task` file is a ZIP of TensorFlow Lite models.

<figure>

![A MediaPipe task: a ZIP with several TFLite models](../../diagrams/pparse/formats/mediapipe.svg)

<figcaption>MediaPipe: a bit of padding goes in front of each member, so that the model starts at an even address.</figcaption>
</figure>

## Qualcomm's DLC

A **Deep Learning Container** is for the processors in many Android phones. It has a text about its origin, a FlatBuffers file for the graph, and another for the weights. There's no public description of the inside. What's known has been worked out by people who looked.

<figure>

![A DLC file: a ZIP with metadata, a model and its parameters](../../diagrams/pparse/formats/dlc.svg)

<figcaption>DLC: both FlatBuffers members have eight bytes in front that aren't FlatBuffers.</figcaption>
</figure>

(Among biologists, DLC is short for DeepLabCut, a program that follows animals in videos. It has nothing to do with this file.)

## Sony's NNabla

**NNabla** gives you a choice. An `.nnp` file is a ZIP with the network as protobuf *text*, and the weights as protobuf or HDF5. For small devices there's `.nnb`, which has nothing to do with ZIP: five tables of numbers, packed as tightly as possible.

<figure>

![NNabla: a ZIP for people and a compact binary for devices](../../diagrams/pparse/formats/nnabla.svg)

<figcaption>NNabla: the same model, once for people and once for a chip.</figcaption>
</figure>

## NNEF

**NNEF** is from the Khronos Group, known for OpenGL. It's a folder. There's a text file with the graph that reads like a small program, and one `.dat` file for each tensor, with a header of 128 bytes.

<figure>

![NNEF: a folder with a graph as text and one file for each tensor](../../diagrams/pparse/formats/nnef.svg)

<figcaption>NNEF: the name of a variable is the path of its file.</figcaption>
</figure>

It came out in 2018, with the same aim as ONNX. You know which of the two you've heard of. A good format isn't enough; the large frameworks need to write it.

## NNR, or what the video people did

And here's one that isn't an archive. The group that made MP3 and the video formats asked whether they could squeeze a neural network just as they squeeze a film. The result is a standard, ISO/IEC 15938-17.

<figure>

![An NNR stream: units, each with a size and a kind](../../diagrams/pparse/formats/nnr.svg)

<figcaption>NNR: a stream of units like in a video. The weights are rounded and then coded as tightly as possible.</figcaption>
</figure>

It gets much smaller than gzip could, because it doesn't promise to give the same numbers back. It also can't be read by hand at all: its fields don't even start at whole bytes.

## 7z and RAR

These two aren't model formats, but models come in them.

**7z** has a signature that starts with `7z`, followed by a pointer to the end, where the list is. Files that are alike are packed in one stream, which is good for the size and bad for getting at a single one. The list itself may be compressed too.

<figure>

![A 7z archive: a pointer at the front, streams, and the list at the end](../../diagrams/pparse/formats/sevenzip.svg)

<figcaption>7z: 32 bytes at the front say where to find the list at the back.</figcaption>
</figure>

**RAR** starts with `Rar!`, and was made by Eugene Roshal. It's the *Roshal Archive*, hence R, A, R. It's a chain of blocks like tar. The method of compression isn't free, though the program for unpacking it is available.

<figure>

![A RAR archive: a signature and a chain of blocks](../../diagrams/pparse/formats/rar.svg)

<figcaption>RAR: every block has a checksum, a size and a kind.</figcaption>
</figure>

Remember the two broken models from the pickle chapter? They were PyTorch files, but packed as 7z and not as ZIP. PyTorch couldn't load them the normal way, and the scanner didn't look into them.

> **Rule.** An unusual wrapper around a usual thing deserves a second look. Somebody went to some trouble.

## APK, where models live on a phone

An Android package is a ZIP with its own rules. A model is usually in `assets/`, and stored rather than deflated, so that the app can map it into memory. pparse knows such a package by the `AndroidManifest.xml` in its list:

```console
$ pparse parse android/tiny.apk | grep -E '^  *(entry|signing|signature|certificate)' | cut -c1-90
  entry = 40003([["name", "AndroidManifest.xml"], ["method", 8], ["flags", 0], ["crc32", 9
  entry = 40003([["name", "resources.arsc"], ["method", 0], ["flags", 0], ["crc32", 867421
  entry = 40003([["name", "assets/model.json"], ["method", 0], ["flags", 0], ["crc32", 240
  entry = 40003([["name", "lib/arm64-v8a/libtiny.so"], ["method", 0], ["flags", 0], ["crc3
  entry = 40003([["name", "lib/x86_64/libtiny.so"], ["method", 8], ["flags", 0], ["crc32",
  entry = 40003([["name", "META-INF/CERT.SF"], ["method", 8], ["flags", 0], ["crc32", 8036
  entry = 40003([["name", "META-INF/CERT.RSA"], ["method", 8], ["flags", 0], ["crc32", 717
  signature @5:0+785 = 40003([["name", "v1"], ["file", "META-INF/CERT.RSA"]])
      certificate @5:45+738 = 40003([["subject", "CN=Nobody, O=Beispiel, C=DE"], ["issuer"
  signing_block @1:4491+2386 = 40003([["size", 2378]])
    signature @1:4511+1089 = 40003([["id", 1896449818], ["name", "v2"]])
        certificate @1:4579+738 = 40003([["subject", "CN=Nobody, O=Beispiel, C=DE"], ["iss
    signature @1:5612+1105 = 40003([["id", 4031998144], ["name", "v3"]])
        certificate @1:5680+738 = 40003([["subject", "CN=Nobody, O=Beispiel, C=DE"], ["iss
    signature @1:6729+12 = 40003([["id", 305419896]])
    signature @1:6753+100 = 40003([["id", 1114793335], ["name", "padding"]])
```

The manifest and `resources.arsc`, the table of texts and other resources, are binary. pparse reads both, so the first line tells you what the app is:

```console
$ pparse parse android/tiny.apk | head -1 | cut -c1-330
node @1:0+7349 = 40003([["entries", 7], ["package", "org.example.tiny"], ["version_code", 7], ["version_name", "1.2"], ["label", "Tiny"], ["min_sdk", 26], ["target_sdk", 34], ["permissions", ["android.permission.CAMERA"]], ["features", ["android.hardware.camera"]], ["verified", false], ["dex", 0], ["layout", "apk"], ["signatures
```

The manifest only has a number for the `label`. pparse looked it up in the table. The manifest on its own, as a file, looks like this:

```console
$ pparse parse android/manifest.axml
node @1:0+1288
  element @1:764+500 = 40003([["name", "manifest"], ["attributes", 40003([["android:versionCode", 7], ["android:versionName", "1.2"], ["package", "org.example.tiny"]])]])
    element @1:860+100 = 40003([["name", "uses-sdk"], ["attributes", 40003([["android:minSdkVersion", 26], ["android:targetSdkVersion", 34]])]])
    element @1:960+80 = 40003([["name", "uses-permission"], ["attributes", 40003([["android:name", "android.permission.CAMERA"]])]])
    element @1:1040+100 = 40003([["name", "uses-feature"], ["attributes", 40003([["android:name", "android.hardware.camera"], ["android:required", false]])]])
    element @1:1140+100 = 40003([["name", "application"], ["attributes", 40003([["android:label", 40003([["reference", 2130771968]])], ["android:hasCode", false]])]])
```

The code of an app is in `classes.dex`. pparse lists its classes, methods and strings, but not its instructions. The strings often tell you which model and which library an app uses. This one is small and was made for this book:

```console
$ pparse parse classes.dex | grep -E 'tflite|tensorflow|^  (class|block)' | cut -c1-120
    string @1:922+35 = "Lorg/tensorflow/lite/Interpreter;"
    string @1:1085+21 = "assets/model.tflite"
  class = 40003([["name", "Lorg/example/tiny/Model;"], ["access", ["public", "final"]], ["super", "Ljava/lang/Object;"],
    field = 40003([["name", "NAME"], ["type", "Ljava/lang/String;"], ["access", ["public", "static", "final"]], ["value"
    field = 40003([["name", "TYPE"], ["type", "Ljava/lang/Class;"], ["access", ["static", "final"]], ["value", 40003([["
  block @1:1364+403 = 40003([["name", "weights()[B"], ["width", 1], ["count", 403]])
  class = 40003([["name", "Lorg/example/tiny/Texts;"], ["access", ["interface", "abstract", "annotation"]], ["super", "L
```

A `block` is an array that is written in the code itself. A small model can hide in one, so `pparse hunt` looks into each of them.

Between the last file and the list is a block that no ZIP program sees. It has the signatures. pparse shows whose they are, but doesn't check them: `verified` is always `false`.

Android is lenient when it reads a ZIP. It ignores the flag that says "encrypted", and it takes an unknown method for "stored". Hostile packages set both, and then many tools give up. pparse reads them as Android would, and tells you:

```console
$ pparse parse android/odd.apk | grep -o '"irregular".*'
"irregular", ["it has a method that Android does not know"]]])
"irregular", ["it says that it is encrypted"]]])
"irregular", ["another entry has the same name"]]])
```

## cpio, which starts every Linux

A Linux computer or an Android phone has a small file system that it needs before it can read its disk: the **initramfs**. It's a **cpio** archive. cpio is as old as tar and works in the same way: a label, the contents, the next label.

```console
$ xxd -l 128 cpio/initramfs.img
00000000: 3037 3037 3031 3030 3030 3030 3031 3030  0707010000000100
00000010: 3030 3431 6564 3030 3030 3033 6538 3030  0041ed000003e800
00000020: 3030 3033 6538 3030 3030 3030 3032 3636  0003e80000000266
00000030: 3332 3335 6430 3030 3030 3030 3030 3030  3235d00000000000
00000040: 3030 3030 3038 3030 3030 3030 3031 3030  0000080000000100
00000050: 3030 3030 3030 3030 3030 3030 3030 3030  0000000000000000
00000060: 3030 3030 3037 3030 3030 3030 3030 6b65  00000700000000ke
00000070: 726e 656c 0000 0000 3037 3037 3031 3030  rnel....07070100
```

The label is text once more, this time in hexadecimal. `070701` is the signature. The numbers after it are eight digits each, and the name follows them. The list ends with a file called `TRAILER!!!`, which isn't one.

*And if something comes after the end?* In an initramfs, that's normal. The first archive has corrections for the processor, which the kernel needs very early. Behind it is a second archive, mostly compressed, with the rest. The kernel unpacks one over the other, so pparse shows them all:

```console
$ pparse parse cpio/initramfs.img | cut -c1-76
node @1:0+5258 = 40003([["entries", 4]])
  entry = 40003([["name", "kernel"], ["size", 0], ["mode", 493], ["uid", 100
  entry @1:248+200 = 40003([["name", "kernel/x86.bin"], ["size", 200], ["mod
  entry @1:564+4 = 40003([["name", "init"], ["size", 4], ["mode", 493], ["ui
  entry @1:1140+4 = 40003([["name", "init"], ["size", 4], ["mode", 493], ["u
  trailing @1:5120+138
    node @1:5120+138 = 40003([["members", 1]])
      stream @1:5120+138 = 40003([["index", 0], ["flags", 0], ["mtime", 0],
        data @2:0+512
          node @2:0+512 = 40003([["entries", 2]])
            entry @2:116+10 = 40003([["name", "init"], ["size", 10], ["mode"
            entry @2:248+10 = 40003([["name", "etc/fstab"], ["size", 10], ["
```

`init` is there three times: twice in the archives in front, and once in the compressed one. The kernel keeps the last.

## Summary

`PK` only tells you that it's a ZIP. The names of the members tell you the rest. Behind them you'll meet acquaintances: JSON for the settings, protobuf or FlatBuffers for the graph, HDF5 or plain rows of numbers for the weights. The format's own contribution is often no more than the choice of the names.

One of these acquaintances we've put off twice already. It's time for HDF5.

## Try it

1. You get `face.task`, and you want to know what the second network in it does. What do you do? *(Unpack it, or have pparse open it. It's a TensorFlow Lite file like any other.)*
2. In a Deeplearning4j file, the JSON says that layer 0 has 3 inputs and 4 outputs, with a bias. How many numbers of `coefficients.bin` belong to it? *(3 × 4 + 4 = 16.)*

## Reference

| Format | Extension | Is a | Weights |
| --- | --- | --- | --- |
| Keras 3 | `.keras` | ZIP | `model.weights.h5` |
| Deeplearning4j | `.zip` | ZIP | `coefficients.bin`, large end first |
| ML.NET | `.zip`, `.mlnet` | ZIP | in the `Model.key` streams |
| MediaPipe | `.task` | ZIP | in the `.tflite` members |
| DLC | `.dlc` | ZIP | `model.params` |
| NNabla | `.nnp`, `.nnb` | ZIP; own format | `parameter.protobuf` or `.h5` |
| NNEF | a folder, or `.tgz` | folder | `….dat`, starting with `4E EF` |
| NNR | `.nnr`, `.nnc` | stream of units | coded units, kind 5 |
| APK | `.apk`, `.aab` | ZIP | in `assets/`, `res/raw/` or `lib/` |
| cpio | `.cpio`, `.img` | archive | starts with `070701`, `070702` or `070707` |
| 7z | `.7z` | archive | starts with `37 7A BC AF 27 1C` |
| RAR | `.rar` | archive | starts with `52 61 72 21 1A 07` |
