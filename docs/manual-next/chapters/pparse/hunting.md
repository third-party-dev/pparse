# What's in this heap?

`pparse hunt` looks for models and other known formats in bytes that nobody has sorted: a drive from a lab, a backup whose software is long gone, the image of a disk. You get a list of what is in there, where each thing begins,
and how sure that is, and you can open what was found without unpacking anything.

> **The question.** Which models are in a heap of files, or in a disk image that no program opens? And how far can you trust the answer?

`pparse parse` begins with one file and asks what it is. `pparse hunt` goes through bytes and asks what begins where in them. It needs the plugin `hunt`, which every usual build has. `pparse help hunt` lists its options.

## One command for a drive

The drive of this chapter has six files. One is a set of notes, one says that it's a holiday picture, and one is an image of a disk:

```console
$ pparse hunt drive
drive/
  disk.img
    @4096                                       zip, sure, 328 bytes
      fur.safetensors                           safetensors, sure
      labels.json                               json, sure
    @7424                                       gzip, likely, 284 bytes, end claimed
      (data)                                    tar, sure
        old/fur.zip                             zip, sure
          fur.safetensors                       the same as 4096/fur.safetensors
          labels.json                           the same as 4096/labels.json
    @9208                                       zip, likely, 188 bytes, end claimed
      fur.safetensors                           the same as 4096/fur.safetensors
      labels.json                               the same as 4096/labels.json
  holiday.jpg                                   zip, sure
    cat.safetensors                             safetensors, sure
  llm/
    model-00001-of-00003.safetensors            safetensors, sure
    model-00003-of-00003.safetensors            safetensors, sure
    model.safetensors.index.json                safetensors_index, sure
  group: llm/model.safetensors.index.json: safetensors_index, with 2 of 3 files
    model-00002-of-00003.safetensors: missing
# 6 files in 2 folders
# 13 sure, 2 likely, 0 weak; 14 places looked at, 768 bytes skipped
# 3 are not shown: --all shows all
```

Read it like a list of files. A name is on the left, and on the right is what was found in it. A line that begins with `@` is a place inside a file, counted in bytes from its start.

*Where is `notes.txt`?* It was read, and nothing was found, so the tree doesn't mention it. The last lines count what you can't see: six files were looked at, and three findings are left out because they are in the tree already. `--all` shows everything.

Now go through it from the top.

**`disk.img`** has no format of its own. Between random bytes there's a ZIP archive at 4,096 with a model in it. At 7,424 there's a compressed backup, and in that a tar, and in that the same archive once more. pparse saw that these are equal bytes, so it says `the same as` and doesn't search them twice. The last one, at 9,208, is an archive whose end is gone.

**`holiday.jpg`** isn't a picture. pparse doesn't go by names. It reads the bytes, and these are a ZIP archive with a model in it.

**`llm`** has three files that belong together, and one that should be there isn't.

## How sure is it?

Each finding has one of three words:

| Word | What it means |
| --- | --- |
| `sure` | a parser read it to the end without an error, and the end is where it should be |
| `likely` | one of the two is missing |
| `weak` | it begins like the format, and nothing more came of it |

Weak findings are counted and not shown, unless you ask for them with `--least weak`. In a large file, a few bytes look like the beginning of something by pure chance, and most weak findings are just that.

The archive at 9,208 is `likely`, and `end claimed` says why. A ZIP archive has its table of contents at the end, and here that's cut off. The two files in it are whole, and the first one says where the second begins. But nobody can tell from these bytes whether there was a third.

A finding also says what speaks for it. `--as list` prints one line for each, with the evidence in the sixth field:

```console
$ pparse hunt drive/disk.img --as list | head -4
# offset, length, format, confidence, end, evidence, in
4141	88	safetensors	sure	claimed, confirmed	header,offsets
4096	328	zip	sure	exact	end-record,directory,member
0	88	safetensors	sure	exact	contents,name	4096/fur.safetensors
```

An archive with an `end-record` that leads to a `directory`, which leads to a `member`, wasn't made by chance. A lone `header` would be a different matter.

## What only has a name

Most files are no models. Another folder has a picture, a table, and a lump of old bytes:

```console
$ pparse hunt attic
attic/
  cover.jpg                                     png, framed, sure (PNG image data); the name says jpeg
  old.bin
    @3067                                       zip, sure, 328 bytes
      fur.safetensors                           safetensors, sure
      labels.json                               json, sure
    @1000                                       png, framed, sure, 67 bytes (PNG image data)
    @3895                                       sqlite3, framed, likely, 4096 bytes (SQLite 3.x)
  pixel.png                                     png, framed, sure (PNG image data)
  rent.csv                                      csv, named (table with commas); only by its extension
# 4 files in 1 folder
# 4 sure, 0 likely, 0 weak; 4 places looked at, 102 bytes skipped
# 5 named by a catalog and not opened
# 1 are not shown: --all shows all
```

pparse has no parser for PNG, CSV or SQLite. But it has a **catalog**: a list of some 2,500 formats, each with the few bytes that it begins with, or the extension that it usually has. Most of it comes from `libmagic`, which is what the program `file` uses. So these files get a name.

`named` comes below `weak`. A parser that says `weak` has looked at the format, and wasn't convinced. Here nobody has looked at all: the first bytes fit, or only the extension does, and that's everything we know.

*Then how does pparse know how long the picture is?* A PNG file is a chain of chunks. Each has a length, and a checksum at its end, and the last one is called `IEND`. To follow such a chain nobody has to know what a pixel is. For some 90 formats the catalog has a recipe of this kind, a **frame**, and then the line says `framed`. It comes with the same three words as a parser's finding, but they are about the frame:

- `sure`: checksums cover all of it, and they are right. Nothing was changed or lost.
- `likely`: the header, a table or the chunks say where it ends, and that much is there.
- `weak`: it is cut off, a checksum is wrong, or the end is only a mark that was found, as for PDF.

GIF, FLAC and TIFF have small parsers for the same purpose. A frame of a FLAC file doesn't say how long it is, so somebody has to go through it bit by bit, and that is more than a recipe can say.

A frame has a start and an end, so you can cut the thing out. But nobody has opened it. The hunt goes on in there, and a file system image that has a model in it `holds 1 finding`. The map still calls the rest of its bytes unexplained.

*Why is `cover.jpg` a PNG picture?* Because its bytes say so. If the name and the bytes disagree, the bytes win, and the line says what the name would have been.

Two rules keep the noise down:

- **Where something begins, everything counts.** A file or an entry of an archive has a known start, so two bytes can be enough, or the extension. The extension alone is only believed for formats without such a mark. A `.png` that doesn't begin like one gets no name.
- **In the middle of a file, only long marks count.** That's how the picture and the database in `old.bin` were found. A mark of two bytes would be found there thousands of times by chance.

A name never hides anything. If you install a parser for one of these formats, it takes over, and the name is gone. `--no-catalog` leaves the names out, and the report is then what the parsers alone say.

You can have a catalog of your own, for the formats of your camera or your company. Write them down like those in `tools/catalog/own.toml` of pparse, let `make_catalog.py --from` turn that into a file, and give it to the hunt with `--catalog`.

## Files that belong together

Large models are cut into pieces, and a small index says which tensor is in which piece. After the last file of a folder, the tree says what belongs together:

```console
$ pparse hunt drive/llm
drive/llm/
  model-00001-of-00003.safetensors              safetensors, sure
  model-00003-of-00003.safetensors              safetensors, sure
  model.safetensors.index.json                  safetensors_index, sure
  group: model.safetensors.index.json: safetensors_index, with 2 of 3 files
    model-00002-of-00003.safetensors: missing
# 3 files in 1 folder
# 3 sure, 0 likely, 0 weak; 2 places looked at, 208 bytes skipped
```

The index names three files, and two are there. So you know what to look for, and that no program will load this model until you have it.

pparse only says this if a file names the others, or if the names fit a rule of the format, as in `net.param` and `net.bin`. Two models in one folder are neighbors, and that proves nothing.

The names in an index were written by somebody else, and `../../etc/passwd` is a name, too. If one leads out of the folder, pparse prints it with a remark and doesn't follow it.

## Open what you found

With `--paths`, each finding comes with its unipath. The start of each path is cut off here, to make it fit:

```console
$ pparse hunt drive/disk.img --paths | sed 's|file://.*/drive|drive|' | tail -n +8 | head -6
  @7424                                         gzip, likely, 284 bytes, end claimed
    drive/disk.img#dat+slice:/?offset=7424&length=284#ns+pparse:/?id.parser=gzip&id.pversion=0.1.1&hint.by=header,block&hint.end=claimed
    (data)                                      tar, sure
      drive/disk.img#dat+slice:/?offset=7424&length=284#dat+gzip:/#ns+tar:/
      old/fur.zip                               zip, sure
        drive/disk.img#dat+slice:/?offset=7424&length=284#dat+gzip:/#ns+tar:/old/fur.zip#ns+zip:/
```

A path can go further than the list does. Take the last one, add the name of the model and its format, put quotes around it, and `pparse get` opens that:

```console
$ pparse get 'drive/disk.img#dat+slice:/?offset=7424&length=284#dat+gzip:/#ns+tar:/old/fur.zip#ns+zip:/fur.safetensors#ns+safetensors:/' | cut -c1-79
node @2:557+88 = 40003([["header_length", 64], ["data_offset", 72], ["tensor_co
  object @2:565+64
    member @2:566+62 = "fur"
      object @2:573+55
        member @2:574+14 = "dtype"
          string @2:583+5 = "F32"
        member @2:590+12 = "shape"
          array @2:599+3
            int @2:600+1 = 4
        member @2:604+23 = "data_offsets"
          array @2:620+7
            int @2:621+1 = 0
            int @2:624+2 = 16
  tensor @2:629+16 = 40003([["name", "fur"], ["dtype", "F32"], ["shape", [4]],
```

That's a model in an archive in a tar in a compressed stream in the middle of an image, and nothing had to be unpacked by hand. To get the archive as a file of its own, stop earlier in the path and ask for the bytes:

```console
$ pparse get 'drive/disk.img#dat+slice:/?offset=4096&length=328' --bytes > fur.zip
$ python3 -m zipfile -l fur.zip
File Name                                             Modified             Size
fur.safetensors                                1980-01-01 00:00:00           88
labels.json                                    1980-01-01 00:00:00           14
```

Some paths have more behind a `?`, such as `hint.end=claimed`. Those are notes for people: why somebody believed this, on the day that they found it. `get` doesn't need them.

## What nobody can explain

For a disk image, what was *not* found can matter as much. `--map` says for each byte whether something accounts for it:

```console
$ pparse hunt drive/disk.img --map | sed -n '/^map/,$p'
map: offset, length                             what is there
  0, 4096                                       unexplained
  4096, 45                                      explained: zip @4096
  4141, 88                                      explained: zip @4096, safetensors @4141
  4229, 195                                     explained: zip @4096
  4424, 3000                                    unexplained
  7424, 284                                     explained: gzip @7424
  7708, 1500                                    unexplained
  9208, 45                                      explained: zip @9208
  9253, 88                                      explained: zip @9208, safetensors @9253
  9341, 55                                      explained: zip @9208
  9396, 702                                     unexplained
# 7 sure, 2 likely, 0 weak; 8 places looked at, 466 bytes skipped
# 2 are not shown: --all shows all
```

The parts add up to the size of the file, and there's no gap between them. Where a model lies in an archive, both are named.

*Is there something hidden in the unexplained parts?* Here it's random bytes. In general you can't know, and that's the point of printing them. Compressed data without a header looks exactly like this, and so does anything encrypted.

Sometimes the bytes do give a hint. `heap.bin` has a small archive three times. Between the first two are 65,536 weights as F32, then the same weights as F16, and random bytes at the end. No header says so:

```console
$ pparse hunt dump/heap.bin --map | sed -n '/^map/,$p' | grep -v explained:
map: offset, length                             what is there
  328, 262144                                   unexplained, resembles f32
  262800, 131072                                unexplained, resembles f16
  394200, 50000                                 unexplained, resembles random
# 8 sure, 0 likely, 0 weak; 12 places looked at, 306 bytes skipped
# 3 are not shown: --all shows all
```

How can it know? Weights are mostly small numbers, half of them negative. In an F32, the last of the four bytes has the sign and most of the exponent. For small numbers that byte takes only a few values, while the others take all of them. So a quarter of the bytes crowd together, and with F16 it's half. pparse counts how often each value occurs in blocks of 64 KiB, and compares.

That's a resemblance and not a finding. It says where to look with a tool that can show numbers, and it doesn't say what they belong to. On ordinary files, less than 3 in 100 of the unexplained bytes looked like quantized weights that weren't there. The other words are `bf16`, `i8` and `i4` for smaller numbers, `packed` for weights in a few bits, and `text`, `filled` and `random`. Less than 16 KiB gets no hint.

## For a program

`--as json` writes one record on each line, and each has an `id` and the `parent` that it's in. A few lines of Python get a list of all models that are worth a look:

```python
# models.py
import json
import sys

names = {}
for line in sys.stdin:
    r = json.loads(line)
    if "name" in r:
        names[r["id"]] = r["name"]
    if r["record"] == "finding" and r["format"] == "safetensors":
        print(r["confidence"], r["length"], names.get(r["parent"]))
```

```console
$ pparse hunt drive --as json | python3 models.py
sure 88 disk.img
sure 88 fur.safetensors
sure 88 disk.img
sure 80 holiday.jpg
sure 80 cat.safetensors
sure 112 model-00001-of-00003.safetensors
sure 112 model-00003-of-00003.safetensors
```

There are more lines here than in the tree. The records keep a finding even if the tree would show it only once, because a program can sort that out better than a person can. Nothing is left out for being weak, either.

What only has a name is a record of its own kind, `named`, so this program doesn't trip over it.

If a file can't be read, the hunt says so and goes on, and the exit code is 1. So a script can tell *nothing there* from *couldn't look*.

## Which pparse, and how many at once

There are [two hosts](hosts-and-plugins.md), one in Rust and one in Python. Both can hunt, and for the same bytes they print the same report. So it doesn't matter which one you ask, except for the time that it takes.

The one in Python needs about 20 times as long. On an image of a disk we measured 4.7 MB/s, where Rust did 84. For one gigabyte that's three and a half minutes against twelve seconds. For a folder of downloads you may not care. For a whole drive, build the one in Rust.

`--jobs` says how many files are hunted at the same time:

```text
pparse hunt /mnt/drive --jobs 8
```

The report stays the same, in the same order, whatever the number is. If you say nothing, Rust takes up to four for a folder, and Python takes one.

*Why not always as many as there are processors?* There are two reasons:

- **Each job needs its own memory.** The 256 MiB for the findings are for one file, so eight jobs may take eight times as much. In Python each job is also a process of its own, with its own plugins to load. For a handful of small files that costs more than it saves.
- **A job is a whole file.** One large image isn't cut up, so there `--jobs` changes nothing.

The limit for memory is also the one place where the two hosts can differ. The same tree takes more room in Python, so it reaches the limit earlier, and then it drops details that Rust still keeps. If that matters to you, raise `--memory`.

## What it leaves out on purpose

pparse goes on behind a finding that is right, and doesn't search its inside byte by byte. That's faster, and it avoids false alarms: a tensor is full of numbers, and some of them look like the start of something. But a place that nobody searches is a good place to hide in. `--everything` searches there, too.

There are limits for the hostile case, such as an archive that unpacks to ten million times its size. They hold for each file, and each has an option. There can be 16 containers in one another (`--levels`), 100,000 things in containers (`--contents`), 256 MiB of unpacked bytes and 20 times the file (`--decoded`), and 256 MiB of memory for the findings (`--memory`). If one is reached, the output says what wasn't examined. A part of a disk or an update that was searched up to the limit is listed as `searched only in part`. A finding too large for that memory is `likely`, and the reason is among its data. You can then parse it by itself.

Three things a hunt can't do:

- **Find what has no mark.** Weights without a header are only numbers. The map shows them as unexplained, at best with a hint.
- **Put a file together again** if its pieces are scattered over a disk.
- **Say that something is harmless.** A finding tells you what the bytes are, and not what they do.

Not every format is found in the middle of a file. Most that have a mark are, some 80 in all: archives and compressed streams, programs, GGUF, HDF5, NumPy, pickle, ONNX, TFLite and many more. JSON has no mark, and neither do some old formats that begin with a small number and a name, such as Caffe's. Those are found where something else says where they begin: as files, or in containers.

## Summary

`pparse hunt` takes files, folders and images, and says what begins where. Believe `sure`, check `likely`, look at the evidence if it matters, and take `named` as a hint. The tree is for reading, the paths open each finding, the map shows what's left over, and the records are for programs. What was not examined is always said, since that isn't the same as nothing.

Often it takes a single clue. In 2007, John Maloof paid about 400 dollars at a Chicago auction for a box of negatives from a storage locker. Nothing on it said who had taken them, until a name turned up on one envelope two years later: Vivian Maier, who had worked as a nanny, and whose
pictures now hang in museums. In a heap of files, the envelope is an index that names its pieces, or an archive with names in it. So look at those first, and the rest falls into place.

A heap isn't always a disk. The next chapter looks for models in the memory of a program.

## Try it

1. `make_files.py` in this chapter's folder makes the drive. Delete `model-00003-of-00003.safetensors`, zip the folder `llm`, and hunt the archive. Is the answer the same as for the folder?
2. Change one byte in the middle of the archive at 4,096. What becomes of it, and what of the model in the backup? *(The copies aren't equal any more, so the second one is searched for itself.)*
