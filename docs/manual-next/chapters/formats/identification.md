# Which format is this?

This chapter is for a file whose format you don't know. It shows what the name, the first bytes and the structure can tell you, and has a table of all the signatures in this book.

> **The question.** What do you do with a file whose name you can't trust, or that has none?

## Three kinds of evidence

The person at the door of a wedding has three ways of finding out whether you're a guest. They can ask your name, look at your invitation, or ask you who's getting married.

**The name** is the extension. It's quick, and proves next to nothing. At least ten of the formats in this book have used `.bin`, and nine have used `.model`.

**The invitation** is the signature. It's much better. But anybody can carry an invitation, and some formats don't send any. Such first bytes are called **magic numbers**, and it began with programs. The first Unix computers started one by loading the file and jumping to its first byte, so that had to be an instruction: jump over the header. As a number, it was 0407. Later the jump wasn't needed anymore, but by then other programs had begun to look at the number to see what a file was.

**Knowing who's getting married** is the structure. Is the length plausible? Do the offsets stay inside the file? Does the list of parts end where the file does? A wrong format hardly ever passes this by accident.

pparse uses all three, in this order: *extension*, *magic*, *structure*. The strongest evidence wins.

```console
$ cat torch.pt > holiday.jpg
$ pparse parse holiday.jpg | head -1
node @1:0+1170 = 40003([["archive", "torch/"], ["tensor_count", 1]])
```

The name says it's a picture, and the content is a PyTorch model. pparse has gone by the content.

### More than one answer

A PyTorch file is a ZIP file too. Both are correct. So the ZIP gets a claim, and so does PyTorch, and PyTorch's own plugin knows that it's the more special one: it says that it *supersedes* ZIP. A plugin for a format on top of another also has to be able to say no. Otherwise it'd take every ZIP for a model.

### No answer

```console
$ printf 'hello' > strange
$ pparse parse strange
pparse: no plugin identifies strange; name one with --parser
```

"I don't know" is a good answer. It's far better than a wrong one that's given with confidence.

## With your own eyes

If a tool gives up, or if you don't have one, ask in this order.

1. **Look at the first 16 bytes** and the table below.
2. **Look at bytes 4 to 7.** Four letters there mean FlatBuffers.
3. **Look at the end.** ZIP, 7z, TensorFlow's table and several others keep their important things there.
4. **Is it text?** Then the first line or the first name decides.
5. **Is it packed?** `1f 8b`, `PK`, `28 b5 2f fd`: unpack it, and start again.
6. **Does it start with a small number?** Then it may be a length. Go there and see if something begins.
7. **Does it look like noise, from the first byte?** Then it's compressed, encrypted, or plain weights. For weights in 32-bit floats, every fourth byte is often `3c`, `3d`, `bc` or `bd`.

Number 7 is worth a look, because you'll meet it so often. These are the weights in the middle of our BERT:

```console
$ xxd -g1 -s 200000 -l 64 bert.safetensors
00030d40: 42 03 2f 3d c7 03 03 3b 74 0b 33 bc a5 a2 a5 bc  B./=...;t.3.....
00030d50: 83 ae 17 3c 8f 7a 34 bc d4 22 0b 3d de fe e3 bc  ...<.z4..".=....
00030d60: ab 0e be bc 1e 39 b9 bc e6 5a 94 3c d0 7a c4 bb  .....9...Z.<.z..
00030d70: 90 ed be bc d0 21 79 3c ef 0c 96 bc dc 47 89 3b  .....!y<.....G.;
```

Look down the last column, and the fourth, the eighth and the twelfth. `3c` and `bc`, `3d` and `bd`: floats between 0.008 and 0.12, plus and minus. That's what weights look like.

## When it's two things at once

Some formats look at the front, and some at the end. So one file can satisfy two of them. You've met TFLite with a ZIP at the end. That one is intended. It can also be done on purpose to make two programs see two different things, and then it's called a **polyglot**.

pparse tells you when several plugins claim a file with equally good evidence. As a person, you can add a simple check: does the format explain *the whole file*? If a model ends at byte 5,000,000, and the file is 9 MB, ask about the rest.

> **Rule.** Identifying a format isn't finished with the first bytes. It's finished when every byte belongs to something.

## The table

These are the signatures of this book, sorted by the first byte. Unless there's another number, they're at offset 0.

| Bytes | Text | Format |
| --- | --- | --- |
| `00 04 02` | | NNR |
| `01 48 45 46` | `.HEF` | Hailo |
| `02 00` | | Tengine (weak) |
| `03 00 00 00` | | kmodel version 3, Torch7 (weak) |
| `04 00 00 00` | | Torch7 (weak) |
| `04 22 4d 18` | | LZ4 |
| `08` | | often protobuf: ONNX, Core ML, SavedModel and others |
| `0c db 3a 2a` | | OCDBT manifest |
| `1f 8b` | | gzip |
| `28 b5 2f fd` | | Zstandard |
| `2f 4e 00 00` | `/N` | VN model |
| `30 37 30 37 30 31` | `070701` | cpio; `070702` and `070707` are other variants |
| `37 7a bc af 27 1c` | `7z` | 7z |
| `42 5a 68` | `BZh` | bzip2 |
| `43 42 4d 31` | `CBM1` | CatBoost |
| `45 44 4c 31`, `45 44 4c 32` | `EDL1`, `EDL2` | ESP-DL |
| `47 47 55 46` | `GGUF` | GGUF |
| `47 49 46 38` | `GIF8` | GIF |
| `49 4d 47 44 4e 4e` | `IMGDNN` | Imagination |
| `49 49 2a 00`, `4d 4d 00 2a` | `II*`, `MM` | TIFF, in both byte orders; BigTIFF has `2b` |
| `49 4d 4f 44` | `IMOD` | Huawei OM |
| `4c 44 4d 4b` | `LDMK` | kmodel, version 4 and later |
| `4c 49 54 45 52 54 4c 4d` | `LITERTLM` | LiteRT-LM |
| `4d 4c ef 52` | `ML.R` | MLIR bytecode |
| `4d 5a` | `MZ` | Windows program |
| `4e 4e 43 33` | `NNC3` | Samsung |
| `4e ef` | | a tensor of NNEF |
| `50 4b 03 04` | `PK` | ZIP, and all that are made of it |
| `50 ed 55 ba` | | CUDA fatbin |
| `52 4b 4e 4e` | `RKNN` | Rockchip |
| `52 61 72 21` | `Rar!` | RAR |
| `66 4c 61 43` | `fLaC` | FLAC |
| `66 74 72 74` | `ftrt` | TensorRT |
| `6b 74 6e 63` | `ktnc` | CNTK, older kind |
| `74 72 65 65 0a` | `tree` | LightGBM |
| `7b` | `{` | JSON; `7b` and a letter `L`: XGBoost in UBJSON |
| `7f 45 4c 46` | `.ELF` | Linux program |
| `7f 4d 45 46` | `.MEF` | Cambricon |
| `80 02` to `80 05` | | pickle |
| `89 48 44 46` | `.HDF` | HDF5, and all that are made of it |
| `93 4e 55 4d 50 59` | `.NUMPY` | NumPy |
| `ac ed 00 05` | | Java objects |
| `ca fe ba be` | | Apple program for several processors, Java class |
| `cf fa ed fe` | | Apple program |
| `fd 37 7a 58 5a` | `.7zXZ` | xz |

At other places:

| At | Text | Format |
| ---: | --- | --- |
| 4 | `TFL3` | TensorFlow Lite |
| 4 | `CIR0` | Circle |
| 4 | `ENNC` | Samsung, without the wrapper |
| 4 | `ARMN` | Arm NN |
| 4 | `KaNN` | Kalray |
| 4 | `TOSA` | TOSA |
| 4 | `ET12` | ExecuTorch |
| 4 | `MSL1`, `MSL2` | MindSpore Lite |
| 8 | `{` | Safetensors, after a length |
| 257 | `ustar` | tar |
| 512, 1024, 2048, … | `.HDF` | HDF5 with something in front |
| last 8 bytes | `57 fb 80 8b 24 75 47 db` | the index of a TensorFlow checkpoint, LevelDB |
| last 22 bytes | `PK 05 06` | ZIP |

And these have no signature. You know them by their structure, their neighbors or their names: MessagePack, Flax, BSON, UBJSON, FlexBuffers, TFRecord, MNN, JAX export, everything in plain protobuf, and all the files that are nothing but weights.

## Summary

You don't trust the name. You look at the first bytes, then at bytes 4 to 7, then at the end. You take a signature as a strong hint, and the structure as proof. And you ask whether the format accounts for the whole file. If nothing fits, that's a result too.

That's the end of the tour. You've seen how some eighty formats store a model, and that there are only about ten ideas behind them.

## Try it

1. What is a file that starts with `18 00 00 00 41 52 4d 4e`? *(Arm NN.)*
2. A file starts with `50 4b 03 04`, and its name ends in `.docx`. Is it a Word document? *(Probably. To be sure, look for `word/document.xml` in its list.)*
3. In the table above, which signatures are only an English word that has been written backwards? *(`LDMK` and `IMOD`, for instance. The computer wrote a number, small end first.)*
