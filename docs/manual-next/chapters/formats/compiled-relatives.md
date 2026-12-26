# More things made for one machine

In the last chapter we opened model files and found programs in them. It also happens the other way round. A model goes missing, and it turns up in the middle of a program: an app on a phone, a driver, the firmware of a camera.

So we need two kinds of formats here. First come the ones that programs are stored in. Then come the remaining chips, each with a format of its own.

> **The question.** How do you recognize machine code, and where in it would you look for a model?

## Programs

Every operating system has its own format for programs. They look different, and do the same three things: they say which processor it's for, which parts go into memory, and which names the outside may use.

**ELF** is used by Linux, Android and nearly every small device. The first bytes are `7f`, then `ELF`:

```console
$ xxd -g1 -l 20 /bin/ls
00000000: 7f 45 4c 46 02 01 01 00 00 00 00 00 00 00 00 00  .ELF............
00000010: 03 00 3e 00                                      ..>.
```

The `02` says 64 bits, and the `01` after it that the small end comes first. At 18 is the processor: `3e 00`, which is an ordinary PC.

<figure>

![An ELF file: header, program headers, sections, and a table of sections](../../diagrams/pparse/formats/elf.svg)

<figcaption>ELF: code is in .text. A model that's been built in is usually in .rodata, "read-only data".</figcaption>
</figure>

**PE** is used by Windows, for programs and DLLs. It starts with `MZ`, the initials of Mark Zbikowski, who worked on MS-DOS at Microsoft. At hex `3c` is the place where the real header is, `PE` with two zeros. Everything before that is a tiny DOS program, which to this day says "This program cannot be run in DOS mode".

<figure>

![A Windows PE file: the old DOS header, the PE header, a table of sections](../../diagrams/pparse/formats/pe.svg)

<figcaption>PE: models are often stored as resources, next to the icons.</figcaption>
</figure>

**Mach-O** is Apple's. The magic number is `feedface`, or `feedfacf` for 64 bits. One file may hold the same program for several processors. Then it begins with `cafebabe`, as Java's class files do.

<figure>

![A Mach-O file: a header, load commands and segments; and a universal file with several of them](../../diagrams/pparse/formats/macho.svg)

<figcaption>Mach-O: the load commands say what goes where.</figcaption>
</figure>

> **Story. The café of the dead.** Why would two formats share `CAFEBABE`? James Gosling, who created Java, told it like this. The team used to go for lunch to a place where the Grateful Dead had once played, and they called it Cafe Dead. Someone noticed that this is a hexadecimal number. For the class files a second one was needed, and `CAFEBABE` was the result. Apple's programs for several processors have the same number. If you meet it, look at the next four bytes. In Apple's file, it's a small number: how many processors. In Java's, it's a version.

**CUDA fatbins** are NVIDIA's programs for graphics cards. "Fat", since they contain the same program for several generations of cards. Each is an ELF file once more, often compressed. They mostly sit inside other programs.

<figure>

![A CUDA fat binary: entries for different graphics cards](../../diagrams/pparse/formats/cuda-fatbin.svg)

<figcaption>Fatbin: the graphics card takes the entry that suits it.</figcaption>
</figure>

### Finding a model in a program

You've learned dozens of signatures by now. So search for them. A program with a GGUF or a TFLite model built in has those letters somewhere in the middle, and the model starts there (or, for TFLite, four bytes earlier). We'll do that in the part on investigations.

## In between: MLIR

**MLIR** isn't for a machine, but for the workshop where the suits are made. Compilers use it for all the stages between a model and its machine code. It comes as text and as bytes:

```console
$ xxd -g1 -l 32 func.v4.mlirbc
00000000: 4d 4c ef 52 09 4d 4c 49 52 32 34 2e 30 2e 30 67  ML.R.MLIR24.0.0g
00000010: 69 74 00 01 2d 07 03 07 03 03 07 07 03 03 09 0b  it..-...........
$ strings func.v4.mlirbc | head -12 | tr '\n' ' '
R	MLIR24.0.0git builtin func stablehlo module return multiply sym_name tiny function_type main
```

The signature is `ML`, the letter `ï`, and `R`: the I has two dots, so that no ordinary text looks like that. After it is the version of the format and the name of the program that made it. The names are at the end of the file, so a file that's cut off has lost them.

<figure>

![MLIR bytecode: numbered sections with a length each](../../diagrams/pparse/formats/mlir.svg)

<figcaption>MLIR: sections with a number and a length. "stablehlo" among the names says that it's from JAX or TensorFlow.</figcaption>
</figure>

## Chips

These all have the same plan: a header, a description of inputs and outputs, and a block that only the chip understands. We'll go through them quickly.

**Hailo** makes chips for cameras and cars. A `.hef` file starts with `01 48 45 46`, HEF with a 1 in front. It has a protobuf description that you can read, and then the block. All its numbers have the large end first.

<figure>

![A Hailo HEF file: header, protobuf and compiled words](../../diagrams/pparse/formats/hailo.svg)

<figcaption>Hailo: a checksum covers everything after the header.</figcaption>
</figure>

**Cambricon**'s format can fool you at first sight. It starts with `7f 4d 45 46`: `MEF` instead of `ELF`, with the same `7f` in front. If you only look at the first byte and an E, you'll be wrong.

<figure>

![A Cambricon model: a table of functions with kernels](../../diagrams/pparse/formats/cambricon.svg)

<figcaption>Cambricon: parts of the header are leftovers from the memory of the program that wrote it.</figcaption>
</figure>

**kmodel** is for the Kendryte chips, which cost a few dollars and are popular with hobbyists. The signature is `KMDL`, backwards, except in version 3, which has none.

```console
$ xxd -g1 -l 16 v5.kmodel
00000000: 4c 44 4d 4b 05 00 00 00 20 00 00 00 00 00 00 00  LDMK.... .......
```

The number after it is the version, and it matters: there are five in use, and from one to the next nearly everything has moved.

<figure>

![kmodel files, version 3 and version 5](../../diagrams/pparse/formats/kmodel.svg)

<figcaption>kmodel: one name, several formats.</figcaption>
</figure>

**Tengine** is a small program for running networks on boards with ARM processors. It writes its internal structures as they are, joined by offsets, and has no signature. It starts with a version: `02 00`. There are millions of files that start with `02 00`, so you need to follow the offsets and see whether they make sense.

<figure>

![A Tengine model: structures joined by offsets](../../diagrams/pparse/formats/tengine.svg)

<figcaption>Tengine: something like FlatBuffers, made by hand.</figcaption>
</figure>

**Samsung NNC** is for the Exynos chips in Galaxy phones. `NNC3` at the front, a FlatBuffers file signed `ENNC` at 4,096, and then the program. (Don't confuse it with the `.nnc` of the MPEG standard from the archive chapter.)

<figure>

![A Samsung NNC file: wrapper, FlatBuffers model, and a program](../../diagrams/pparse/formats/nnc.svg)

<figcaption>Samsung NNC: each part begins at a multiple of 4 KB.</figcaption>
</figure>

**IMG DNN** is for the chips by Imagination. It starts with `IMGDNN`. That's the end of what is publicly known.

<figure>

![An IMGDNN file: a signature and an unknown block](../../diagrams/pparse/formats/imgdnn.svg)

<figcaption>IMG DNN: an honest map of an unknown land.</figcaption>
</figure>

**VN models** are from JOYY, a company for live video. They're the small networks that find your face in the picture, and put the cat ears on it. They start with `2f 4e 00 00`. The names of all networks are in the file twice, and that was a great help to those who worked out the format. If you find the same names at two places, you know that you've read everything in between correctly.

<figure>

![A VN model: names, networks with weights, names again, programs](../../diagrams/pparse/formats/vnnmodel.svg)

<figcaption>VN model: the weights are 16-bit floats, right in the layers.</figcaption>
</figure>

## Summary

Programs have a header with the processor, a table of parts, and names. A model in a program is found by its own signature, mostly among the read-only data or the resources. The chips' formats have a readable frame around an unreadable core, and the more you know about the frame, the less you need to guess.

That was the last format. What's left is to put them all in one table, and to ask how a program chooses among them.

## Try it

1. A file starts with `ca fe ba be 00 00 00 02`. What is it? *(An Apple program for two processors.)*
2. And `7f 4d 45 46`? *(A model for a Cambricon chip.)*

## Reference

| Format | Starts with | Extension |
| --- | --- | --- |
| ELF | `7f 45 4c 46` | none, `.so`, `.o` |
| PE | `4d 5a` | `.exe`, `.dll` |
| Mach-O | `cf fa ed fe` (64 bits), `ce fa ed fe` (32), `ca fe ba be` (several) | none, `.dylib` |
| CUDA fatbin | `50 ed 55 ba` | `.fatbin` |
| MLIR | `4d 4c ef 52` | `.mlirbc`, `.mlir` as text |
| Hailo | `01 48 45 46` | `.hef` |
| Cambricon | `7f 4d 45 46`, or `cambricon_offline` | `.cambricon` |
| kmodel | `4c 44 4d 4b`; version 3: `03 00 00 00` | `.kmodel` |
| Tengine | `02 00` | `.tmfile` |
| Samsung NNC | `4e 4e 43 33` | `.nnc` |
| IMG DNN | `49 4d 47 44 4e 4e` | various |
| VN model | `2f 4e 00 00` | `.vnnmodel` |
