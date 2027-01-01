# Naming one thing: unipaths

<!-- files from: nesting -->

A unipath is a line of text that says where something is, even if it's inside a file inside another file. This chapter shows how to read one and how to write one.

> **The question.** How do you write down where something is, when it's inside something, inside something else, so that
> another person or program arrives at exactly the same bytes?

The [Explorer chapter](explorer.md) shows how to browse these addresses alongside parsed fields.

## Directions

You can't give the address of a tensor in an archive as a number, since its bytes may not even exist until something is decompressed. But you can start at the file, which everyone can find, and give directions from there.
In Costa Rica, where many streets have gone without signs, an address might be "200 meters north of the church, blue house." It works, as long as you start at the right church and take the steps in order.

Here's the way to the tensor in the nested archive of the last chapter. Read it from left to right:

```console
$ pparse get 'delivery.tar.gz#dat+gzip:/#ns+tar:/release.zip#ns+zip:/model.safetensors#ns+safetensors:/bias'
tensor @3:72+8 = 40003([["name", "bias"], ["dtype", "F32"], ["shape", [2]], ["data_offsets", [0, 8]], ["nbytes", 8]])
```

Between the `#` signs are the legs of the trip:

| Leg | Directions |
| --- | --- |
| `delivery.tar.gz` | Start at this file. |
| `dat+gzip:/` | Decompress it. |
| `ns+tar:/release.zip` | That's a tar. Take the entry with this name. |
| `ns+zip:/model.safetensors` | That's a ZIP. Take this entry. |
| `ns+safetensors:/bias` | That's a Safetensors file. Take this tensor. |

This is a **unipath**. Each leg is written like a small web address, and what it begins with is its type. There are three:

| Type | What it is | Examples |
| --- | --- | --- |
| `dev` | a **device**: something with numbered blocks, like a disk | an SSD, a partition |
| `dat` | **data**: bytes from a first to a last | what's in a file, an unpacked `.gz` |
| `ns` | a **namespace**: names, and something behind each | a ZIP, a tar, a model with named tensors |

There's no `dev` in the example, because it begins at a file, and so does everything that you do with pparse. You need `dev` to say which disk the file is on.

You never have to go all the way. Stop after any leg and you have what's there, and with `--bytes` its contents:

```console
$ pparse get 'delivery.tar.gz#dat+gzip:/#ns+tar:/release.zip' --bytes > release.zip
$ python3 -m zipfile -l release.zip
File Name                                             Modified             Size
model.safetensors                              1980-01-01 00:00:00           80
```

## Names, positions and keys

What counts as a name depends on the format, as it should. In an archive it's a file name. In a GGUF file it's a tensor or a piece of metadata, whichever has it.

JSON has no names in that sense, but it does have a structure to walk through. So there the path is a series of keys and positions, counted from 0:

```console
$ echo '{"layers": [{"size": 64}, {"size": 128}]}' > config.json
$ pparse get 'config.json#ns+json:/layers/1/size'
int @1:35+3 = 128
```

If a key itself has a `/` in it, write `~1` for it, and `~0` for a `~`. That rule wasn't invented here. It's from JSON Pointer, an internet standard from 2013, and
borrowing it means one less thing to learn.

*What if two things have the same name?* It happens more than you'd think. A tar can hold the same file twice, since adding to a tape meant writing the new version at the end. This one does:

```console
$ pparse get 'ustar.tar#ns+tar:/data' --bytes; echo
new
$ pparse get 'ustar.tar#ns+tar:/data?id.occurrence=1' --bytes; echo
old
```

You get the last, which is also the one you'd be left with after unpacking. The others can be asked for by number. This is no idle detail. Two programs that disagree about which duplicate
counts are looking at two different models in the same file.

## Checking that you've arrived

Directions go stale. One of the best-known landmarks in San José is "la Coca-Cola", named after a bottling plant that became a bus station. If you know the story, that's a fine
place to start from. If you don't, you'll walk around looking for a factory.

So a leg can say what you should see when you get there. The keys that begin with `is.` are checks:

```console
$ pparse get 'delivery.tar.gz#dat+gzip:/?is.size=10240#ns+tar:/release.zip' | cut -c1-60
entry @2:512+201 = 40003([["name", "release.zip"], ["size",
  node @2:512+201 = 40003([["entries", 1]])
    entry = 40003([["name", "model.safetensors"], ["method",
      data @3:0+80
        node @3:0+80 = 40003([["header_length", 64], ["data_
          object @3:8+57
            member @3:9+55 = "bias"
              object @3:16+48
                member @3:17+13 = "dtype"
                  string @3:25+5 = "F32"
                member @3:31+11 = "shape"
                  array @3:39+3
                    int @3:40+1 = 2
                member @3:43+20 = "data_offsets"
                  array @3:58+5
                    int @3:59+1 = 0
                    int @3:61+1 = 8
          tensor @3:72+8 = 40003([["name", "bias"], ["dtype"
$ pparse get 'delivery.tar.gz#dat+gzip:/?is.size=9999#ns+tar:/release.zip'
pparse: dat+gzip:/?is.size=9999: is.size is 9999, but it has 10240 bytes
```

Besides the size there's `is.hash`, which takes a checksum. With one of those, a path says two things at once: where to look, and what has to be there. If the file was replaced, even by one that looks the same, the path won't quietly lead you to the wrong thing.

> **Rule.** A path that somebody will follow later should say what it expects to find.

## Paths that leave the file

Large models are often split over several files, with an index that says which tensor is where. A unipath through the index crosses over by itself:

```console
$ pparse get 'model.safetensors.index.json#ns+safetensors-index:/a'
tensor @2:64+1 = 40003([["name", "a"], ["dtype", "I8"], ["shape", [1]], ["data_offsets", [0, 1]], ["nbytes", 1]])
$ pparse get 'model.safetensors.index.json#ns+safetensors-index:/b'
tensor @2:64+1 = 40003([["name", "b"], ["dtype", "I8"], ["shape", [1]], ["data_offsets", [0, 1]], ["nbytes", 1]])
```

The two tensors are in different files, and you didn't have to know that. This is a convenience with teeth, though. If a file can name another one, what
stops it from naming your private keys? pparse only follows references to files in the same folder or below it. A name that begins with `/` or climbs up with `..` is refused.

## Summary

A unipath is directions from a file to one thing inside it: a chain of legs joined by `#`, where `dat` legs give bytes and `ns` legs find something by name. A third type, `dev`, is for disks and other devices. When names repeat, the last one counts, unless
you say otherwise. The `is.` checks turn a location into a location plus a promise.

Here a unipath began at a file. It can also begin at the disk that the file is on: [From the disk to the tensor](disk-to-tensor.md) shows how. The unipath manual is about the notation as a whole.

Two chapters now have talked about plugins as if it were obvious what they are. It isn't, and there's a reason why they're never allowed near a file.

## Try it

1. Write the path to the *second* entry called `data` in `ustar.tar` without relying on the default. *(`?id.occurrence=2`, or `last`.)*
2. How would you write the path to a key called `a/b` in a JSON file? And a file whose name contains a `#`? *(`ns+json:/a~1b`; write the `#` as `%23` in a `file:` URL.)*
