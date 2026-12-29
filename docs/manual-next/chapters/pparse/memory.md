# What does a program remember?

This chapter finds models in the memory of a program, in a dump or while it runs. It's worth a look when the file on the disk is encrypted or packed: to use a model, a program has to unpack it, and there it usually lies in the open. At the end, the same hunt goes through an S3 bucket.

> **The question.** Which models does a program have in its memory, at which addresses, and what is lost on the way from the file to there?

This chapter needs a pparse that can hunt and that has the sources for memory. Both are options of the build: "Hunting" and the menu "Sources: bytes that are not files". [Building pparse](../developer/pparse-building.md) shows the menu. If you haven't used `pparse hunt` before, begin with [What's in this heap?](hunting.md).

## Memory has holes

A file starts at 0 and has no gaps. The memory of a program is different. It's a huge range of numbers, the **addresses**, and only here and there is something behind them. Each such piece is a **region**: the program itself, its libraries, the heap where it keeps its data, and files that it has *mapped*, which means that the system shows them as if they were memory.

A **dump** is a copy of these regions in a file. The usual form on Linux is a core file, which `gcore`, a part of the debugger gdb, writes for a program that goes on running: `gcore -o cats 1234`. There's also a plain form, for what other tools write: the bytes, and beside them a list that says where they're from. The sample of this chapter is a plain dump, so small that you can read its list:

```console
$ cat cats.dump.regions
# address  length  offset in the dump  label
0x7f3a10000000 8192 0 r-- /srv/cat.safetensors
0x7f3a20000000 16384 8192 rw- [heap]
0x7f3a30000000 32768 24576 rw-
0x7f3a40000000 12288 - r-- /srv/dog.safetensors
```

In the last line is a `-` where the others have an offset. That region was there, but the dump doesn't have its bytes.

> **A warning.** A dump has everything that the program had in memory at that moment: passwords, keys, and what its users wrote. Treat it like the most secret thing in it. Don't mail it, don't put it into a bug report, and delete it when you're done.

> **Story. Cooled memory.** In 2008, a group around Alex Halderman at Princeton pulled the memory out of running computers. People believed that such memory forgets everything the moment the power goes. Cooled with a can of compressed air held upside down, it kept nearly every bit for minutes, long enough to put it into another machine and read the keys of encrypted disks from it.

## Hunting there

Put `dump:` before the name, and hunt:

```console
$ pparse hunt dump:cats.dump
dump:cats.dump
  0x7f3a10000000-0x7f3a10002000 r-- /srv/cat.safetensors
    @0x7f3a10000000                             safetensors, likely, 1104 bytes, end claimed
  0x7f3a20000000-0x7f3a20004000 rw- [heap]
    @0x7f3a20001310                             zip, sure, 134 bytes
      labels.json                               json, sure
# 3 regions of memory in 1 source, 1 not read
# 2 sure, 1 likely, 0 weak; 3 places looked at, 22 bytes skipped
```

Each region with a finding is a heading, with its addresses, what the program may do there (`r` read, `w` write, `x` run), and the file that was mapped. The archive is in the heap, where a program keeps what it made itself. Perhaps no file ever had it, and here it is with its address.

Regions that touch are treated as one, and the name is that of the first. So don't be surprised to find a library under the name of another file.

*Why is the model only "likely", if a file with the same bytes would be "sure"?* A safetensors file has a header that says how long it is. In a file, pparse can compare that with where the file ends. Memory has no such end: behind the model come zeros up to the end of the page, and then something else. So the length stays a claim. A ZIP archive has its own end record, and is sure anywhere.

One region is missing from this list, and it's the largest. It has no finding. `--map` shows what is known about the bytes themselves:

```console
$ pparse hunt dump:cats.dump --map | tail -5
  0x7f3a30000000-0x7f3a30008000 rw-
  map: offset, length                           what is there
    0x7f3a30000000, 32768                       unexplained, resembles f32
# 3 regions of memory in 1 source, 1 not read
# 2 sure, 1 likely, 0 weak; 3 places looked at, 22 bytes skipped
```

This is what often remains of a model. The program read the file, kept the numbers, and threw the header away. Without the header there are no names, no shapes and no format, and pparse doesn't make one up. It says what the bytes look like: numbers of 32 bits.

## What wasn't read

The summary says that one region was not read. The records say which:

```console
$ pparse hunt dump:cats.dump --as json | grep '"record":"skipped"'
{"record":"skipped","id":"5","parent":"1","name":"r-- /srv/dog.safetensors","address":"0x7f3a40000000","size":12288,"why":"unreadable"}
```

There was a dog model, and it isn't in the dump. That's normal, and easy to miss. **gdb and Linux leave files out that are mapped and weren't changed**, since the file is on the disk anyway. Most loaders map their models, so an ordinary dump may lack just what you're looking for. If the program is yours, tell Linux before you dump it that you want everything:

```text
echo 0x7f > /proc/1234/coredump_filter
```

## Open what you found

An address works like an offset. `--paths` prints the path of each finding, and `pparse get` opens it. The number in the path is the address in decimal:

```console
$ pparse get 'dump:cats.dump#dat+slice:/?offset=139887621706512&length=134#ns+zip:/labels.json' --bytes
["cat", "dog"]
```

A large program can have more memory than you want to search. `--range` takes the addresses that matter, as `FROM-TO` or `FROM+LENGTH`, and `--time` ends a hunt after so many seconds and says what it didn't reach:

```console
$ pparse hunt dump:cats.dump --range 0x7f3a20000000+0x4000 --as list
# offset, length, format, confidence, end, evidence, in
# dump:cats.dump 0x7f3a20000000-0x7f3a20004000 rw- [heap]
0x7f3a20001310	134	zip	sure	exact	end-record,directory,member
0	14	json	sure	exact	contents,name	0x7f3a20001310/labels.json
# 1 region of memory in 1 source, 3 not read
# 2 sure, 0 likely, 0 weak; 2 places looked at, 22 bytes skipped
```

## A program that runs

On Linux you don't need a dump. `process:1234` is the memory of the program with that number. pparse halts it first, all of its threads, because memory that changes while you read it would give findings that never existed. When the hunt is over, the program goes on.

This is a hunt in a small program of ours that had read a model and mapped it, too. Addresses are different each time, so yours will be. Lines that are cut out are marked with `...`:

```text
$ pparse hunt process:1346609
process:1346609
  0x400000-0xb94000 r-- /usr/bin/python3.14
    @0x400000                                   elf, likely, 7477160 bytes, end claimed
  0x2127c000-0x2148d000 rw- [heap]
    @0x2144fa90                                 safetensors, likely, 1104 bytes, end claimed
...
  0x7c6f4ea2f000-0x7c6f4ec5b000 rw- /.../cat.safetensors
    @0x7c6f4ea2f000                             safetensors, likely, 1104 bytes, end claimed
    @0x7c6f4ea30000                             elf, likely, 36840 bytes, end claimed
...
# 7 regions of memory in 1 source, 3 not read
# 0 sure, 12 likely, 8 weak; 3620 places looked at, 0 bytes skipped
```

The program had said itself that its two copies were at `0x2144fa90` and `0x7c6f4ea2f000`. The programs in the list are Python and its libraries.

A few things to know before you do that to a program that matters:

- **It stands still while you hunt.** A server doesn't answer meanwhile, and whoever waits for it may give up. If that's a problem, take a dump and hunt in the dump.
- **It goes on, whatever happens to pparse.** If pparse crashes or is killed, Linux lets go of the program. Some programs notice that they were interrupted, as they would with any debugger.
- **You need the right to do it.** Many systems allow only a debugger that started the program, or root. pparse then says `denied`, and names the setting: `kernel.yama.ptrace_scope`.
- **Nothing is written,** and memory that belongs to a device isn't read, since reading alone can change what a device does. `--unsafe` allows it for a range that you name.

## A bucket

A source can also bring names instead of addresses. `s3:` is one, for objects in Amazon's S3 or in a store that speaks like it. It's written in Python, and to have it you put a short program among your plugins:

```sh
cat > sources/pparse-source-s3 <<'EOF'
#!/usr/bin/env python3
from thirdparty.pparse.source_s3 import main
main()
EOF
chmod +x sources/pparse-source-s3
```

`s3:BUCKET` is then like a folder, `s3:BUCKET/models/` is a part of it, and `s3:BUCKET/models/cat.zip` is one object. The report names each object that way, and `pparse get` opens it by that name. Each is copied whole before pparse looks into it, so a hunt in a bucket costs what it costs to download it.

A public bucket needs no more. For another, write your keys into a file that only you can read, and say where it is:

```sh
cat keys
# access-key = ...
# secret-key = ...
# session-token = ...
export PPARSE_CREDENTIALS_S3=keys AWS_REGION=eu-central-1
```

The third line is only for keys that expire. pparse doesn't look for the keys of other programs, such as those in `~/.aws`: which account it uses is for you to say. It gives them to this source alone, and no report or message has them. For a store that isn't Amazon's, `AWS_ENDPOINT_URL` is its address, and keys go only to one with `https:` or to your own computer.

We have tried this with a server of our own that checks every signature, and with the two signatures that Amazon published as examples. We have not tried it with an account at Amazon.

## What can't be found

- **A model in pieces.** Many programs copy each tensor to a place of its own. The pieces are there, at best with a hint, and nobody can put them together again without knowing how the program did it.
- **A model that's somewhere else.** The memory of a graphics card isn't part of the program's memory.
- **Where some formats end.** TFLite doesn't say how long a model is, so the finding goes on to the end of the region. When we tried this with a model of 4 MB, the finding had 125 MB.

We tried it with 249 files, among them twelve published models, in a dump of 2.7 GB. Each was mapped once and read once. All that can be known without the name of a file was found, 211 of 249, at the right address. The rest were mostly texts.

## Summary

Memory is a set of regions with addresses, and a source brings them to pparse: `dump:` from a file, `process:` from a program that is halted meanwhile. `s3:` brings the objects of a bucket, which are like the files of a folder. Whole models are found there as in the image of a disk, mostly as `likely`. A model without its header is only a hint, and one that was copied in pieces is lost. Always look at what wasn't read, since a mapped model is often missing from a dump. And a dump is as secret as the most secret thing in it.

## Try it

1. `make_files.py` in this chapter's folder makes the dump. Change the `-` in the last line of the list to `0`. Which findings do you get, and why is the second model the same as the first?
2. Hunt in `cats.dump` without `dump:`. The findings are the same. What's missing?
