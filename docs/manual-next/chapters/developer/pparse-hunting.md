# Where does it begin?

`pparse hunt` finds models and other files in bytes that have no names, such as the image of a disk. This chapter shows how that works inside, and how to make it find a format of yours.

> **The question.** How does pparse find formats in bytes that nobody has named, and why should you believe what it says?

The hunt is in every usual build, and [the chapter on building](pparse-building.md) says how to leave it out.

## A disk without a table

The sample for this chapter is a tiny disk image. It has a ZIP archive, then the first 200 bytes of the same archive, then a compressed backup that has the archive in it once more. Between them is `ff`, as in memory that was erased. Without options, the hunt prints a tree for people. `--as list` has a line for each finding:

```console
$ pparse hunt disk.bin --as list
# offset, length, format, confidence, end, evidence, in
4096	324	zip	sure	exact	end-record,directory,member
9620	267	gzip	likely	claimed	header,block
0	10240	tar	sure	exact	contents	9620/(data)
0	324	zip	sure	exact	contents,name	9620/(data) > 0/old/photos.zip
7420	189	zip	likely	claimed	header,next
# 3 sure, 2 likely, 0 weak; 6 places looked at, 289 bytes skipped
```

Five findings, and the last field says where one is that isn't in the file itself. `9620/(data) > 0/old/photos.zip` is a way: at 9,620 there's a gzip stream; in its data, at 0, a tar archive; in that, an entry with this name. The offset counts from there, so the archive is at 0: it is the whole entry. No byte of it can be seen in the image.

There are three steps between the bytes and this list, and a different part of pparse is in charge of each.

## Sweep: the host looks for marks

A format declares **tags** in its manifest: a few bytes, where they are in the format, and simple checks of the numbers around them. Looking for all tags at every byte is a job for one tight loop, and it needs no knowledge of any format. So the host does it. The plugin `hunt` sends a request, `sweep`, and gets back the places.

This works like a metal detector. It covers a lot of ground, and it beeps at bottle caps. In 2 GB of ordinary files, with the formats of pparse-models, there were 93,000 beeps. About 9,000 of them led to something: mostly programs, compressed streams, rows of gzip files, and code for GPUs.

> **Story. A heap for a contest.** In 2006, DFRWS, a conference on digital forensics, set its guests a puzzle: a file of raw bytes, as if from a disk whose table of contents was gone. Finding files in such a heap is called **carving**, and it's easy to do badly. Every picture of a certain kind begins with the same few bytes, so you search for those, and you find all of them, and also every place where these bytes stand by chance. The puzzle was as much about false alarms as about files.

## Judge: the format digs

For each beep, somebody has to dig, and only the format knows how. So the host asks the plugin whose tag it was. This is the **judge step**: a small piece of code that gets a place, may read some bytes around it, and gives a verdict. `--judge` prints them:

```console
$ pparse hunt disk.bin --judge
# judged hits: offset, format, tag, checks, verdict
4096	zip	local	+	candidate 4096 141 exact 141 part header,next
4237	zip	local	+	candidate 4237 48 exact 48 part header,next
4398	zip	end	+	candidate 4096 324 exact 324 end-record,directory,member
7420	zip	local	+	candidate 7420 141 exact 141 part header,next
7561	zip	local	+	candidate 7561 48 exact 48 part header,next
9620	gzip	member	++	candidate 9620 1267 open 10 header,block
# 6 hits in 10887 bytes
```

Look at the third line. The hit is at 4,398, but the archive starts at 4,096. A ZIP archive has its table at the end, so its judge walks backwards: from the end record to the directory, from there to the first member, and only when that is really there does it say yes. The words at the end are what it checked.

A verdict has one of three kinds of **end**:

- **exact**: the bytes themselves say where it stops, and that was checked.
- **claimed**: a header says so, and headers can be wrong.
- **open**: nobody knows yet. The end of a gzip stream is where the decoder stops, so its judge doesn't guess. The hunt has it parsed before it looks at the next hit, and goes on behind it.

A judge has to be quick, and it may not decode anything. It is also asked about bytes that are pure chance, thousands of times in each file. `any` in `pparse-sdk/src/trial.rs` tests a judge with damaged bytes, and stops at the first read out of bounds.

> **Rule.** Whoever can answer a question cheaply asks it first. Whoever can answer it reliably has the last word.

## Decide: the plugin `hunt`

The verdicts go back to the plugin `hunt`, which makes one story out of them. It has a few rules, and all are in `spec/hunting.md`. Two can be seen here.

The archive at 4,096 is whole, so its two members, which were judged as parts, are swallowed. The cut one at 7,420 has no end record. There, two parts touch, 141 bytes and 48, so they are joined to one finding of 189.

Each finding is then parsed by the ordinary parser, as if the range were a file. This gives the **confidence**. It's `sure` if the parser came to its end and the end of the range is certain. It's `likely` if one of the two is missing. If the parser got nothing out of it, it's `weak`, and isn't shown unless you ask with `--least weak`.

Some formats have no end that you could look for. An XML document is over when its root element is closed, and nothing says so but the grammar. Its parser is made for files, so on a disk it fails at the first byte that follows. That's a complaint about the file and not about the document. So before it fails, the parser adds a node of the kind `trailing` for what's left. The hunt takes its beginning for the end of the finding, and the finding is `likely`. Java's serialized objects, LightGBM's text, NNEF's tensors and TensorRT's plans end the same way.

*Why not have the parser try every place, and skip the judge?* A parser believes that it has the right file. It would report a damaged one, tens of thousands of times.

Why does an open end have to wait? Put 300 gzip files one behind the other, and the result is a valid gzip file with 300 members. A hunt that doesn't wait takes the second one for a beginning, too, and the third. It finds 300 files that overlap, and reads the last one 300 times.

## What's inside

A container opens a new space. Its entries have a beginning, an end and often a name, so for each one the plugin first asks what it would be as a file. If there's exactly one answer, that's a finding. If not, the entry is hunted like the disk was. The gaps between entries are looked at, too, since that's where you'd hide something.

A name is evidence, never proof. An archive called `model.json` is found as an archive, and `name-disagrees` is added to its evidence.

Now it gets dangerous. A file of 10 MB can unpack to 10 GB, and an archive can hold itself. So there are limits, and they're for the whole hunt. A limit for each archive would be no limit, since there can be any number of archives:

| Limit | Default | Option |
| --- | --- | --- |
| containers in one another | 16 | `--levels` |
| things in containers | 100,000 | `--contents` |
| unpacked bytes | 256 MiB, and 20 times the file | `--decoded` |
| memory for findings | 256 MiB | `--memory` |

A parse that alone needs more than the memory stops with the error `limit`, and its finding is `likely`: nothing was wrong with the bytes. When the trees below the findings get too large together, those that are done are let go, and only the findings stay.

Equal contents are hunted once, and the copies refer to the first. Two entries with the same name get a number, as in `x.zip (2)`, and so do things without a name, as in `(data 2)`. A gap is called `(gap @120)`, after its place. What is behind a limit, encrypted or damaged is in the report with its place, because "nothing found" and "not looked at" are different answers.

## Files that belong together

A hunt of one file sees one file. That an index and three shards are one model shows only when the folder is done. Then the host makes a list: each file, which formats it is, and the names that are in the fields which the formats *claim*. This list is a file like any other, and it's parsed: by `hunt`, with the profile `relate`, which makes a node for each group.

*Why write a list only to parse it?* Because the rules are then in a plugin, natively or as WASM, and both hosts can run it. `spec/vectors/relate.json` has lists with their groups, and it takes no folder to test them. An archive gives the same list as the folder it was made from, so it gives the same groups.

A format says in the `claims` of its manifest what belongs to it. With `by_name`, that is a pattern for names, as in ncnn, where `<stem>.bin` belongs to `*.param`. Without it, the names have to be in the file. With `by_id`, names don't count at all: the claim says which fields of the root have the own id, that of the group, and the ids of all. LVM uses it, since the image of a disk can be called anything.

A volume that lies on two disks is in neither file. So when a group of disks is complete, the host opens it once more: the first disk is parsed with the others as `volumes`, and each volume that no disk had alone is hunted like a file.

## Where it is in the code

| Part | Where |
| --- | --- |
| the loop over the bytes | `rust/pparse-hunt` |
| `sweep` and `judge` in the host, and the memory limit | `rust/pparse-core/src/driver/hunt.rs` |
| contents, gaps, copies and the other limits | `rust/pparse-core/src/driver/contents.rs` |
| the rules | `rust/plugins/hunt` |
| the judge of a format | `judge.rs` beside its parser |
| which files belong together | `relate.rs` in `rust/plugins/hunt/src`, and in `rust/pparse-host/src/hunt` the list for it |
| the command | `rust/pparse-host/src/hunt.rs`: the options; `hunt/search.rs`: the walk and the jobs; `hunt/report.rs`: tree, list, records and map |
| the same in Python | in `python/thirdparty/pparse`: `matcher.py` is the loop, `hunt.py` and `contents.py` belong to the driver, `hunt_search.py`, `hunt_report.py` and `hunt_relate.py` to the command |

To give a format a judge, declare its tags and `judge: Some(Judge::Step)` in the manifest, set `JUDGES`, and write `judge`. The one of tar is the shortest to copy from. If the probe of the format can tell chance from a file without its name, `Judge::Probe` is enough, and there's nothing to write. The end is `open` then. Then add the format to `FORMATS` in `tools/bury.py`. That tool hides samples between foreign bytes, whole and cut, hunts for them, and compares. It has caught errors that nobody would have written a test for, such as a comment in a cut archive whose length came from the bytes behind it.

## What it can't do

A format without a mark can't be found in the open. That's so for JSON, and for protobuf messages that begin with a short free text, such as those of Caffe. Inside a container the entry says where they begin and end, and there they are found. What is built on another format, such as PyTorch on ZIP, is recognized as well.

Many formats don't say where they end. A FlatBuffers file has its tables anywhere, so the finding is `open`, and the hunt goes on right behind the mark.

A file whose pieces are scattered over a disk isn't put together again. And a hunt only knows what has a mark: weights without any header are just numbers, wherever they are. For those there's a hint. When everything else is done, the plugin asks for `stats` of what's left, which is how often each byte value occurs in each block, and says what that resembles (`region.rs`).

The host in Python hunts, too, and prints the same bytes, but it takes about 20 times as long: we measured 4.7 MB/s on the image of a disk, where Rust did 84. Limits of memory (`--memory`) are the exception to "the same". A node takes more memory in Python, so its trees are let go earlier, and a hunt that has too many findings stops keeping them earlier.

## Summary

The host sweeps for marks, since that's a matter of speed. The format judges each place, since only it can tell chance from a file. The plugin `hunt` joins the verdicts, has the ranges parsed, and says how sure it is and why. You should believe it as far as the evidence goes, and it's printed in each line so that you can check.

## Try it

`make_files.py` in this chapter's folder writes `disk.bin`. Change a byte in the archive at 4,096: once in the end record, once in the data of a member. Which finding changes, and to what?
