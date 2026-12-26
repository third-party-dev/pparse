# A first session with pparse

Somebody hands you a file called `mystery`. No extension, no note, 1.2 MB. It came off an old laptop, and the only
thing known about its former owner is that they liked language models.

You've read Part 1, so you know better than to load it. You could open a hex dump and start guessing. But this
guesswork has been done before, for a few dozen formats, and written down as a program. This chapter spends ten minutes with that program.

> **The question.** What can you find out about an unknown model file with three commands, and how much of the
> file has to be read for it?

## What is it?

The command that does most of the work is `pparse parse`. The rest of the line only trims what comes back:

```console
$ cp stories260K.gguf mystery
$ pparse parse mystery | head -1 | cut -c1-120
node @1:0+1185376 = 40003([["version", 3], ["byte_order", "little"], ["tensor_count", 48], ["metadata_count", 19], ["ali
```

Nobody told pparse what the file was. It looked at the first bytes, found the letters `GGUF`, and picked the parser
that claims them. You'll recognize the little storyteller from Part 1, under a false name.

How it chooses when the evidence is thinner has a chapter of its own, at the end of Part 3. For now it's enough that names don't count for much. Contents do.

## Reading the tree

The output of `parse` is a tree, one line for each thing that was found, and a thing inside another is indented below
it. Here are three lines from further down:

```console
$ pparse parse mystery | grep -E 'general.name|context_length|"blk.0.attn_q.weight"' | cut -c1-150
    metadata @1:10782+5 = 40003([["name", "general.name"], ["type", "string"], ["value", "llama"]])
    metadata @1:11048+4 = 40003([["name", "llama.context_length"], ["type", "u32"], ["value", 2048]])
  tensor @1:276576+16384 = 40003([["name", "blk.0.attn_q.weight"], ["dtype", "F32"], ["ggml_type", 0], ["dims", [64, 64]], ["shape", [64, 64]], ["offs
```

Every line has the same build. Take the last one apart:

| Piece | Meaning |
| --- | --- |
| `tensor` | what **kind** of thing this is |
| `@1` | which source the bytes are in. 1 is the file you opened |
| `:276576` | the offset where they begin |
| `+16384` | how many there are |
| `= 40003([...])` | what pparse knows about it: a list of names and values |

The number 40003 is a tag that says "a map whose entries are in this order". It's a detail of the notation, and you may
ignore it with a clear conscience.

Such a thing, with its kind, its place and its value, is called a **node**. The place matters more than it seems. For
anything pparse tells you, you can go and look at the bytes yourself:

```console
$ xxd -g1 -s 10782 -l 5 mystery
00002a1e: 6c 6c 61 6d 61                                   llama
```

So `general.name` is "llama", and there it is. A tool that shows its working can be checked, and one that
only shows results has to be believed.

## Asking for one thing

Usually you want one thing and not a tree of hundreds. For that there's `pparse get`, with the file and the name
of what you're after:

```console
$ pparse get 'mystery#ns+gguf:/llama.context_length'
metadata @1:11048+4 = 40003([["name", "llama.context_length"], ["type", "u32"], ["value", 2048]])
$ pparse get 'mystery#ns+gguf:/blk.0.attn_q.weight'
tensor @1:276576+16384 = 40003([["name", "blk.0.attn_q.weight"], ["dtype", "F32"], ["ggml_type", 0], ["dims", [64, 64]], ["shape", [64, 64]], ["offset", 262400], ["nbytes", 16384]])
```

The part after `#` says: *in this file, read as GGUF, the thing called ...* Keep the quotes, because a shell
has its own ideas about `#` and `?`. These paths are called unipaths. They can do a good deal more than this, and they get their own chapter soon.

With `--bytes`, you get the contents instead of the description. Here they go into a file, and NumPy picks them up from there:

```console
$ pparse get 'mystery#ns+gguf:/blk.0.attn_q.weight' --bytes > q.f32
$ python3 -c "import numpy; print(numpy.fromfile('q.f32', '<f4').reshape(64, 64)[0, :4])"
[ 0.04439279  0.07974771 -0.00892535  0.01989523]
```

Those are the first four weights of the first attention layer. The whole path from an anonymous file to a matrix in Python took
two commands, and at no point did the model run.

A misspelled name is told to your face:

```console
$ pparse get 'mystery#ns+gguf:/blk.0.attn_q.wieght'; echo "exit $?"
pparse: ns+gguf:/blk.0.attn_q.wieght: nothing is named "blk.0.attn_q.wieght"
exit 2
```

The exit status is for scripts. It's 0 when all went well, and something else when it didn't.

## How much did it read?

The option `--stats` ends the output with what the work cost. The memory figure depends on the machine, so
this shows only the bytes:

```console
$ pparse parse mystery --stats 2>&1 | grep -o 'bytes_read=[0-9]*'
bytes_read=65798
$ pparse parse yolov5su.safetensors --stats 2>&1 | grep -o 'bytes_read=[0-9]*'
bytes_read=65798
```

The second file is a detector of objects in photos and is 31 times larger. The number of bytes that were read is the
same. In both cases the description of the model fits in the first piece that pparse reads, and it never went back for
more. It noted where each tensor is and left it there.

> **Rule.** Finding out what's in a file and reading its contents are two different jobs. Do the first before you pay for
> the second.

## What does it know?

`pparse plugins` lists the formats that the installation can read. Each is a separate module called a **plugin**:

```console
$ pparse plugins | grep -E '^(gguf|json|pytorch|safetensors|zip) |(onnx|tflite) '
gguf 0.1.0 native
json 0.2.0 native
pytorch 0.1.0 native
safetensors 0.2.0 native
zip 0.1.0 native
profile onnx (protobuf)
profile tflite (flatbuffers)
```

That's a small part of the list, which has several dozen lines. The ones that say "profile" are a good example of how it grows. ONNX has no parser of its own. It's a
description that teaches the protobuf parser what an ONNX file means.

If a file isn't one of these, pparse says so and doesn't guess:

```console
$ head -c 300 /dev/zero > nothing.bin
$ pparse parse nothing.bin; echo "exit $?"
pparse: no plugin identifies nothing.bin; name one with --parser
exit 2
```

You can overrule it with `--parser NAME`. That's useful when you know something that the file doesn't say, and it's a quick way to
get nonsense when you don't.

## Summary

Three commands go a long way. `pparse parse` prints everything in a file as a tree of nodes, each with its kind, its place and what is known of it. `pparse get`
fetches one thing by name, or its bytes. `pparse plugins` says which formats are known. For either of the models here, all of that took a
single read of 64 KB and a little.

This file was whole, small and honest. The next one is 200 GB, and the one after that was cut off in the middle.

## Try it

1. Which nodes of `mystery` hold the vocabulary of the model? *(`tokenizer.ggml.tokens`, `scores` and `token_type`.)*
2. Take any `metadata` line of type `u32`, and find its four bytes with `xxd -s`. Read them as little-endian. Do you agree with pparse?
