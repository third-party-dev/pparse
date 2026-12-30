# Hunting: tags, sweep, judge, stats, contents

`pparse parse` asks what a source is. A **hunt** asks where in a source something begins, where it ends, and how sure that is. This file has what hosts and
plugins need for it: the tags in a manifest, three requests, and the rules for names. The schemas are in [cddl/manifest.cddl](cddl/manifest.cddl) and
[cddl/step.cddl](cddl/step.cddl), the shared cases in [vectors/hunt.json](vectors/README.md).

A hunt is a parse like any other. Its parser, the *hunt plugin*, owns the range that is searched (the **space**, which is the span of its node), and has the
policy: what to look for, what to skip, what to report. The host finds tags and calls other plugins for it. Formats say how they are recognized.

    hunt plugin --sweep--> the host finds tags --> hunt plugin --judge--> the format's plugin answers for each hit

**Only a hunt may send these requests.** In any other parse, `sweep`, `judge`, `stats` and `contents` are an invalid output (host-semantics rule 1), with the error `unsupported` and the message
`sweep, judge, stats and contents are only for a hunt`. A host that cannot hunt refuses them always.

## Tags

A **tag** is a small pattern that says where a format could be. Tags are in the `identification` object of a manifest, a profile or a bundle, beside `magic`.
**Identification of files ignores `tags` and `judge`**: they never change which parser opens a file.

| Field of a tag | Meaning |
|---|---|
| `name` | what a hit is called; unique in its entry, 1 to 63 bytes |
| `bytes` | the pattern: 2 to 64 bytes |
| `mask` | as long as `bytes`: a position matches if `source & mask` equals `bytes & mask`. At least two of its bytes are `ff`. Without it, all bits count |
| `shape` | in place of `bytes`: one of the shapes below |
| `at` | where the pattern is in the format, at most 65,536; `null`: anywhere in it, so a hit does not say where the format starts |
| `align` | the start of the format is a multiple of this, counted from the start of the space; 2 to 65,536, left out for 1. Not with `at: null` |
| `checks` | at most 16 fields near the pattern, see below |

The start of a format is the offset of the hit minus `at`. A pattern whose format would start before the space is no hit. An entry has at most 16 tags.

### Checks

`[need, at, type, test]`: read an unsigned number of `type` (`u8`, or `u16`, `u32`, `u64` with `le` or `be`) at `at` bytes from the first byte of the pattern, which can be negative
(-4096 to 4096), and test it.

| Test | Passes if the number |
|---|---|
| `["range", low, high]` | is at least `low` and at most `high` |
| `["in", [n, ...]]` | is one of these, at most 64 |
| `["mask", mask, value]` | and `mask`, bit by bit, gives `value` |
| `["multiple", n]` | is a multiple of `n`, which is not 0 |
| `["same", at, type]` | equals the number at that other place |
| `["fits", extra]` | plus `extra`, counted from the first byte of the number, is not past the end of the space |

A check has one of **three results**: *passed*, *failed*, or *not known* if one of its numbers is not completely inside the space.

- `need` is `"required"` or `"supporting"`. A place where a required check **failed** is no hit. *Not known* does not drop it: that is what a cut file looks like.
- **`fits` never drops a hit**, for the same reason, so `["required", ..., ["fits", ...]]` is an invalid manifest. An upper limit that makes sense belongs in a `range`.
- A hit reports which checks passed and which are not known. The others failed.

Example, the header of safetensors: a length of 8 bytes, then JSON.

```cbor-diag
{"name": "header", "bytes": h'7b22', "at": 8,
 "checks": [["required", -8, "u64le", ["range", 2, 100000000]],
            ["supporting", -8, "u64le", ["fits", 8]]]}
```

On `40 00 00 00 00 00 00 00 7b 22`, followed by 62 bytes or more, it hits with both checks passed. Followed by 10 bytes it still hits, and the second check failed. On
`01 00 00 00 00 00 00 00 7b 22` it doesn't hit, since the length is below 2. With the space starting at the `7b`, it doesn't hit either: the format would start before it.

### Tags from `magic`

An entry without the field `tags` gets a tag from each `magic` signature that is long enough to be one: at least 4 bytes, 3 of them not zero. It is named `magic-0`, `magic-1` and so on, by the
position in the list (the ones that are too short keep their number), its `at` is the signature's offset, and it has no checks. An entry that names others in
`supersedes` gets none: it is built on another format, which has a tag, and `identify` finds out about the rest. An entry with `tags`, even an empty list, has only
those.

`504b0304` at 0 gives a tag. `7b` does not, and neither does `02000000`.

### Judge

`judge` in `identification` says who can tell whether a hit is the format.

| `judge` | Meaning |
|---|---|
| `"step"` | the plugin has a judge step (below) |
| `"probe"` | the plugin's probe step gives the right answer when the range goes on behind the format. Only for hits of tags with a number as `at` |
| left out | nobody: a hit is a weak hint and nothing more |

A probe that asks for the end of the range, that needs a file name, or that says yes to a file because it could be cut, must not be declared.

### Shapes

A **shape** is a structure that has no fixed bytes and is still strict. The host checks it. There is a short list, the same on all hosts, and a new one is a change of this
specification. A shape tag has `at: 0`, no `mask` and no `checks`, and `align` as the shape says. A host that does not know a shape refuses the manifest.

**`flatbuffer`** (`align` 4): a FlatBuffers buffer with a root table that has at least one field. With *s* the start, all numbers little-endian:

1. *root* = u32 at *s*: from 4 to 65,532, and a multiple of 4.
2. *back* = i32 at *s* + *root*: not 0. The vtable is at *v* = *root* - *back*: from 4 to 65,532, and even.
3. *size* = u16 at *s* + *v*: from 6 to 2,048, and even. *table* = u16 at *s* + *v* + 2: at least 4.
4. The vtable (*v* to *v* + *size*) and the table (*root* to *root* + *table*) do not overlap, and both end inside the space.
5. The numbers after that in the vtable, u16 each, are the places of the fields: each is 0 or from 4 to *table* - 1, no two that are not 0 are the same, and the last is not 0.

If one of the numbers is not completely inside the space, it is no hit. The shape says "some FlatBuffers buffer". Which one is for the judge of the profile. All 20 FlatBuffers
fixtures of pparse and pparse-models pass; in 6.5 GB of programs and libraries of a Linux system, 1,365 places did (2026-12-26).

The bare `flatbuffers` plugin has no tag for that reason. Without a schema, the shape is all that can be tested, and it fits at about 210 places in each GB that have nothing to do with a model, where a format may be falsely `likely` once. A judge couldn't sort them out: the numbers behind the vtable mean
nothing without a schema, and no number says where the buffer ends. So only a profile, which knows its identifier or its fields, finds a FlatBuffers buffer. The bare plugin opens one that somebody points it at.

## Requests

`range` and all offsets are absolute in their source, as everywhere. The range has to be in a source that the node was given, or the output is invalid (host-semantics rule 3).

### sweep

    ["sweep", id, range, tags, align, max]   ->   ["sweep", [[entry, tag, offset, passed, unknown], ...], next]

Finds tags. `tags` is `null` for all that the host knows, or a list of `[entry, tag]`; one that the host does not know is left out without an error, since plugins can be missing. `align` (1 or more)
is the step for the start of a format, counted from the start of the asking node's span, on top of the tag's own; it says nothing about tags with `at: null`. `max` is from 1 to 65,536.

- A hit has its *pattern's first byte* at `offset`, inside the range. The rest of it, and the fields of its checks, may be outside. So ranges that touch neither miss a hit nor
  give one twice. The space for the checks and for the start is the asking node's span, not the range.
- `passed` and `unknown` have one bit for each check, the first check being bit 0. No bit is set for one that failed.
- Hits are in order of offset. At one offset, those of entries that name others in `supersedes` come first, since they say more: an old PyTorch file begins with a whole pickle. Then the order is by entry
  and tag, by the bytes of the names.
- **A reply ends** with the last hit at an offset once it has `max` hits or more, or after 67,108,864 bytes of the range, or at the end of the range. `next` is the offset to go on from,
  or `null` if the range is done. All hits at one offset are in one reply, so it can have a few more than `max`. It can have none and still a `next`.
- Bytes that cannot be read match nothing. If the source ends inside the range, `next` is `null` there.
- **In a mapped source** ([step-contract.md](step-contract.md), "Maps") a run of one value, or of what is missing, that is longer than 65,791 bytes is stepped over but for its last 255, unless a tag of the sweep fits bytes that are all of
  this value. What is stepped over doesn't count for the 67,108,864 bytes. Shorter parts that can't be read are zeros for a sweep, which goes on behind them; where the plugin gives no answer, it ends, and `next` is `null`. A reply also ends after 1,048,576 pieces.
- An image can name the same block a million times. In a hunt, what sweeps go through in a mapped source counts, with 16 bytes more for each piece. What is above 4 times the length of its inputs and 4 MiB counts as decoded. If that is too much, the sweep ends,
  and the asking node gets the error `limit`. A report says that this content was searched only in part ([hunt-report.md](hunt-report.md)).

The number of bytes is a constant of the contract, and so is the order. Every host gives the same replies.

### judge

    ["judge", id, range, hits]   ->   ["judge", [verdict, ...]]

Asks the plugins of 1 to 256 `hits`, `[entry, tag, offset]` each as a sweep gave them, about the space `range`, which is inside the asking node's span as for a sweep. One verdict per hit comes back, in the same order:

| Verdict | Meaning |
|---|---|
| `["no"]` | it is not this format |
| `["undecided", reason]` | nobody can say |
| `["candidate", start, length, end, checked, part, evidence, variant]` | this could be it |

| Field of a candidate | Meaning |
|---|---|
| `start` | where it starts, inside the space |
| `length` | the widest that it can be, up to the end of the space; at least 1 |
| `end` | `"exact"`: the end was found and checked. `"claimed"`: a header says so. `"open"`: not known |
| `checked` | it is valid for this many bytes from `start`, at most `length` |
| `part` | a piece that another of the same entry can continue |
| `evidence` | 1 to 16 words that say why, such as `"end-record"`. Three have a meaning for the hunt: `cut`, the space ends inside of it; `damaged`, it begins right and then breaks; `no-end`, nothing in the format says where it ends, so its parser takes all that it is given |
| `variant` | a word for the version or kind of the format, or `null` |

A **word** has 1 to 32 characters from `a` to `z`, `0` to `9`, `-` and `.`. It is chosen by the plugin and never text from the file.

- **The judge step** is an ordinary step on a context that is thrown away afterwards, as a probe is ([identification.md](identification.md), "The probe step"). The first input has the state
  `["judge", tag, offset]`, the entry's fixed state in full, and the space as its span with its end. `live` and `save` are false. The plugin asks for `bytes` inside the space, in at most 8 steps and
  256 KiB, and answers `done` with the verdict as its state.
- **A verdict depends on one hit and the bytes, and on nothing else:** not on other hits or their order. So neither the size of a batch nor a second judge at the same time can change it.
- **The end is only a claim if the bytes are not there.** A header whose length goes past the space gives a candidate up to the end of the space, `claimed`, and not `no`.
- **By a probe** (`"judge": "probe"`): the host runs the probe over the range from the format's start to the end of the space, with an empty name. `true` is
  `["candidate", start, length to the end of the space, "open", 0, false, ["probe"], null]`, `false` is `["no"]`, and `null` is `["undecided", "probe"]`.
- **The host answers for the plugin** in these cases, always with `undecided`: `"unavailable"`, an entry or tag that is not there, or that has no judge, a hit outside the space, or one whose format would start before it; `"trap"`, a trap; `"limit"`, too many steps or bytes;
  `"invalid"`, anything else that a judge step may not answer, such as ops, another request, `failed`, or a candidate that breaks the rules above.

### stats

    ["stats", id, range, block]   ->   ["stats", counts, next]

Counts bytes. `block` is from 256 to 16,777,216. For each block of the range, the last being shorter if it has to be, `counts` has 1,024 bytes: how often each byte value from 0 to 255 is in it, as u32
little-endian. A reply has at most 256 blocks and covers at most 67,108,864 bytes, but at least one block. `next` is as for a sweep. Bytes that cannot be read are not counted. What the numbers mean is for the hunt plugin.

## The hunt plugin

The plugin `hunt` is a parser that no file is identified as; `pparse hunt FILE` opens a file with it. Its fixed state is a map with none, some or all of these, or `null`:

| Option | Default | Meaning |
|---|---|---|
| `align` | 1 | the step for the start of a format, as in `sweep`. The profile `hunt-disk` has 512, `hunt-memory` 16 |
| `relate` | `false` | parse a list of findings, as the profile `relate` does ("Relating findings") |
| `everything` | `false` | search inside of findings with a right end, too |
| `batch` | 4096 | hits in one sweep. No result depends on it |
| `name` | null | the name of the file, text or bytes, for rule 11 |
| `formats` | `[]` | the entries of the identification table with an extension that the name has, as in "Inside of findings" |

**Hits are looked at one after the other**, in the order of the sweep, and each verdict changes only what comes after it:

1. A hit inside the *checked* range of an earlier finding of the same entry says nothing new and is left out.
2. **Parts are joined** where one starts at the exact end of another of the same entry. Up to 1,024 are kept as long as they could go on; at the end, or if there are more, they are findings.
3. **A whole candidate takes over** the parts of its entry that start inside of it, unless its end is open. A part that starts before it and has an open end is `claimed` to end there.
4. **A claimed end is confirmed** if the space ends there and the evidence has no `cut`, or if one of the first 64 hits in the 4,096 bytes behind it is judged to start exactly there.
5. **The hunt goes on behind** a candidate with an exact or confirmed end, unless `everything` is set. The finding says how many bytes were skipped for it. **An open end** is asked for first: the finding is parsed before
   the next hit is looked at, and if its end is known then (7), or the parser ended without failing, the hunt goes on there. A parser that took all of the range says nothing about the end if the
   evidence has `no-end`, `probe` or `damaged`, so then the hunt goes on behind the hit, and finds what lies further on. If the evidence has `damaged`, it does so in any case. So a row of gzip files, which is itself a valid gzip file, is one finding with several members, and a
   TAR archive one with several files. With `everything`, only the hits of the same entry are left out up to there.

A finding is a node of the kind `finding`, a child of the hunt, with the candidate's range. Nothing is taken back once it is there; what is inside of what is for the reader of the tree. A hunt of a longer file finds all that it found in its beginning, but for two cases: parts are joined, and a weak finding with an open end can become a
member of one of its format that begins before it, such as the last header of a TAR that was cut. Then:

6. `identify` on the range says which format it is, unless the evidence has `whole`: then the format of the tag divides all of the range, and what begins there is only its first part, as in the dump of a chip that begins with an environment of U-Boot. With exactly one winner, that is the format, and the entry of the tag is what it is `on`. If the end is open, only a winner that is a profile of the entry counts, such as OpenVINO on XML:
   others could say no, or yes, for what follows.
7. The range is parsed by the format as a child of the finding. An open end becomes a `claimed` one in four cases: the parser used less than the range, and the finding ends there. Or its tree has a `rest` (below), and the finding ends where that begins. Or it used all of it without failing, no
   content has an error, and the evidence has none of `no-end`, `probe` and `damaged`: then the end of the space confirms it. Or it failed, all contents are listed, and at least one says where it ends (`to`): the finding ends behind the last of these, and a gap there is not its content; if that is the end of the space, `cut` is added to the evidence. What comes after the damage can be another finding.
8. The **confidence**: `sure` if the parser ended without failing and the end is exact or confirmed. `likely` if it ended without failing, or if the evidence has no `damaged` and it failed at a `rest`, or after it gave its root a
   value; but if the end is still open then, the format has to hold something that can be read (`contents`, below). Otherwise `weak`. A parser that
   stopped at a limit found nothing wrong, so without `damaged` that is `likely`, too. A parser that fails never fails the hunt.

**Memory** is a limit of the host, 256 MiB for the store by default. Near it, the host unloads what the parsers made of findings that have ended; they and their contents keep their values, and what was unloaded can be
loaded again. If the parse of one finding takes all of it, that parse fails with the error `limit`, and the hunt goes on: `parse` with the path of the finding reads it without this limit. If the findings alone take more than half of it, the host answers a `child` request of the kind `finding` or `content` with `["error", ["limit", ...]]`, and the hunt counts it in `not_kept`.

### What nothing explains

12. When a file (the hunt's root, not a content) is searched and rule 11 did not make one format of all of it, the hunt asks for `stats` of what is between the findings whose end is exact or confirmed, in blocks of 65,536 bytes that
    begin at the start of each such gap. A gap of less than 16,384 bytes is not asked for, and neither is what is left of one. Each block may resemble something; blocks beside one another that resemble the same are a **region**, a node of the kind `region` below the root with the value
    `{resembles}`. One block alone is a region only if it is all of its gap.

A region is a hint and never a finding: it has no confidence, is not counted, and changes nothing else. `resembles` is the first of these that fits the counts of a block:

| Word | What the bytes look like |
|---|---|
| `filled` | one value again and again |
| `text` | printable ASCII and line ends |
| `random` | every value equally often: compressed, encrypted or random |
| `f32`, `bf16`, `f16` | floating-point numbers near zero with both signs, as weights are |
| `i8`, `i4` | small signed integers around zero, one or two in a byte; `i4` with 8 as its zero |
| `packed` | nearly even, but not by chance: quantized weights of other widths, and some code |

The limits are in the hunt plugin, and can change with its version.

### Inside of findings

What a container holds is a space of its own. When a finding has been parsed, the hunt asks the host for the **contents** of it, and requests a child of the kind `content` for each.

    request  ["contents", id, node, after: uint, max: 1..4096]
    reply    ["contents", items: [* item], next: uint / null, left: uint]
    item     = [kind: "entry" / "gap" / "rest", range / null, name: tstr / bstr / null, formats: [* tstr], error: tstr / null, same: range / null,
                at: [* uint], occurrence: uint / null, to: uint / null]

`node` is a node below the one that asks, and the answer is about what its parser made itself: nodes of the kind `data` below an `entry`, `stream`, `block` or `section`, and nodes of the kind `entry` that have a span and
no `data`. So a format that is built on a container, such as PyTorch on zip, has no contents: its parser knows what the entries are. `next` is what `after` is for the next items.

- `name` is the `name` of the entry's value, which is bytes if it isn't UTF-8, `formats` are the entries of the identification table with an extension that the name has, up to 16. The extensions `bin`, `dat` and `data` say nothing.
- `error` is the code of an error of the entry or its data. With a range, the range is what could be read before the damage. Without one there is nothing to look at: that is so for `unsupported`, such as encrypted data, too.
- A `gap` is a part of the container's span, of 256 bytes or more, that belongs to no entry, and in which there are tags that are not the container's own: a tag of another entry, or more than two of its own. The host knows
  it when all entries are listed, so gaps come last. One that begins where the container does has its first byte left out: the container would be found in itself again.
  For the same reason, an entry whose range is all of the container is not looked at.
- A `rest` is what the parser says is behind the format, a node of the kind `trailing`. It comes first. A parser that takes such a file for a wrong one adds the node, too, and fails then. It does so only if the format is whole before it.
- `same` is the range of an earlier item of this hunt with equal bytes and equal `formats`. The host compares contents of up to 16 MiB, by SHA-256, and remembers the first 65,536.
- `at` is where the entry's node is: its position among the children of `node`, then that among the children of this one, and so on. A gap and a rest have none. `occurrence` says which one the entry is of those with an
  equal name, from 1 in the order of the nodes, if there are several. With these a path to the entry can be written.
- `to` is where the entry ends in the container's own source, as far as it could be read. It is `null` if the entry has an error and its bytes are not a range of that source: nobody knows where the damage is then.
- `left` counts items that are not listed, since a limit is reached. A `rest` is always listed: it says where the format ends.

A content without bytes is not listed, unless it has an error. Then:

9. A content is identified with its name. With exactly one winner it has one finding, for its whole range, with the evidence `contents`, and `name` if the winner is one of `formats` or `name-disagrees` if there are `formats`
   and it is none of them. What it is built on counts, too: `model.zip` may be a PyTorch file. The end is exact, or `claimed` with the evidence `cut-contents` if the content has an error.
10. Any other content is hunted like a file, with the same options but `align` 1. A `rest` is where a finding with an open end ends, which is `claimed` then; otherwise it is a content like a gap. In a gap, the container's own marks are no findings: only a whole candidate of its format is one, whose start is there. A format that looks everywhere as it does at its start, such as JFFS2, has the evidence `anywhere`, and is never one there. Up to two marks don't make a gap worth looking at if they are the container's own, or those of a format that its parser names in `supersedes` and with whose `magic` the container begins, as an APK does with that of a ZIP.

11. **A file that nobody found**: if there is a `name`, and at the end of the hunt no finding begins where the file does, `identify` is asked about the whole file with its name. With exactly one winner that is a finding for the whole
    file, with the evidence `file`, and `name` or `name-disagrees` as in rule 9. Its end is exact if the name agrees and nothing else was found, and otherwise claimed: a disk image can begin like a program. This comes last, so that
    it hides nothing.

**The limits are for the whole hunt**, not for each container: 16 contents in one another, 100,000 contents, and for decoded bytes 256 MiB and 20 times the length of the file. Bytes that are decoded again don't count again,
but no more than 16 times that much is decoded in all: findings that are far from one another can make each read begin at the start.
What is behind a limit is an error with the code `limit`, or counted in `left`.

The value of a content is `{name, kind, at}`, and `occurrence`, `error`, `same` (the range), and `not_examined: true` where they apply; if it was hunted, also what the root of a hunt has. That of its finding counts `contents` and `not_examined`,
where the latter are those with neither a range nor an equal one, and those that are left.

### Values

The value of the hunt's root is `{searched, hits, undecided, skipped, sure, likely, weak}`, and `not_kept` if it is not 0. That of a finding is `{format, confidence, end, checked, evidence}`,
and `on`, `variant`, `also` (the formats, if several fit in rule 6), `parts`, `confirmed`, `skipped` (bytes) and `error` (why the parser failed) where they say something.

## The catalog: formats without a parser

A **catalog** is a list of formats that no plugin reads, with their marks and extensions. The hunt can name them, and no more: nobody opened them. A host can have pparse's own (`formats`), takes each `*.pparse-catalog` in the folders of its plugins, can load others, and can have none. **Without a catalog every
result is as it was**, to the byte, and nothing but a hunt asks it.

### The file

`*.pparse-catalog` has one map (cddl/catalog.cddl), deterministic like all messages, of at most 16 MiB and 65,536 rows:

| Field of a row | Meaning |
|---|---|
| `name` | what the format is called, by the rules below. Several rows can have the same name: they are one format |
| `title` | words for a person, ASCII, 1 to 80 bytes |
| `mime`, `extensions` | as in a manifest; extensions in lower case, without a dot |
| `tags` | as in a manifest, at most 16, and `at` is always a number |
| `sweep` | the tags say enough to be looked for at every place |
| `source` | which of `sources` it is from |
| `frame` | how to find the end, and what to test: see "Frames" |

A host leaves a row out if its name is the name or alias of an entry that is loaded, or if all of its tags are those of such an entry: a tag is, if an entry has one at the same place whose bytes both begin with, as far as the shorter of the two goes, and both have no mask.
Of rows with the same name, the title and the first MIME type that there is are taken, and all tags and extensions. What is left out says nothing, not even by its extension. A file that isn't a catalog is an error, and nothing is hunted.

### Frames

For many formats a few numbers say where a file ends, and a checksum says that nothing in between was changed. That needs no parser: a **frame** is a recipe for it, and it's data. Its places are counted from the start of the format, and all numbers in it are unsigned. A **num** is a number, `["field", at, type]`, or one
of these with nums in it, at most 6 deep: `add`, `sub`, `mul` and `shl` (by at most 63) of two; `align`, the first rounded up to a multiple of the second; `["swap", num, a, b]`, which is *b* if the num is *a*. A num has no value if a field isn't in the range, a result is below 0 or needs more than 64 bits, or something is aligned to 0.

`size` is one of these:

| | The end is | |
|---|---|---|
| `["number", num]` | `claimed` | at the num |
| `["chunks", {...}]` | `exact` if a last chunk was found, else `claimed` | chunks follow each other from `at` on. The next one begins `add` + the `length` field after this one, rounded up to a multiple of `align` from `at`. If `count` is given there are so many, or else they go on until one is the `last`. Without these, they go on as long as each has one of the bytes of `only` and a length that is not outside of `within`, or if there is neither, up to the end of the range. Where one has to come, and another is there, it is no frame. A chunk with a `long` has its length somewhere else if the usual one has that value. `["bytes", n, first]` instead of a `length` is the byte at *n* plus the sum of so many bytes from *first* on |
| `["table", {...}]` | `claimed` | at the greatest `offset` + `length` of the entries, and `add` if it is given, which are `each` bytes long, rounded up to a multiple of `align`, and not before the end of the table |
| `["mark", bytes, extra, which]` | `claimed` | `extra` bytes behind the first or the last place of these bytes |
| `["cases", [[at, bytes, size], ...]]` | that of the size | where the first size says whose bytes are at that place: for a format with two byte orders, or whose length is somewhere else in another version. If none has them, it is no frame |

A chunk with a length of 0 for all of it, a table with more than 4,096 entries, and a num without a value make the frame **no frame**: the thing is only named. So does an end at 0. A `mark` that is looked for as the `last` one makes no frame if the range has more than 64 MiB. `mark` in `chunks` looks for the first such bytes behind the start of the last chunk; the end is behind them, and `exact`.

`sums` are tested if the end is in the range. Each covers `length` bytes from `from`, and those of `zero` (place and length) count as zeros. A chunk's `sum` covers the chunk from that place to its last bytes, which hold it.

The evidence and the confidence are:

| | Evidence | Confidence |
|---|---|---|
| The end is behind that of the range, or a chunk or mark that has to come does not | `cut`; the end is `open`, and it goes to the end of the range | `weak`, and `likely` if a chunk's sum was right |
| The end is in the range | `size`, `chunks`, `table` or `mark` | `likely`; with `mark` as the size `weak` |
| All sums are right, and together they cover the format from its first 64 bytes to its end, or each chunk has one | `sum` as well | `sure` |
| All sums are right, and cover less | `sum-of-header` as well | `likely` |
| One is wrong | `sum-wrong` as well | `weak` |
| One was not tested, since a limit was reached | `sum-not-tested` as well | as without sums |

For all frames of a file together there are 2^20 steps, which are chunks and entries of tables, and 256 MiB that sums and marks may read. What is behind that limit is only named, or its sum isn't tested.

A named thing with a frame is **framed**: it has `confidence` and `end`, its length is that of the frame, and the evidence of the frame comes after that of the name. Its confidence is about the frame. Nobody opened it, so it hides nothing: the hunt has looked inside of it, and `holds` has the ids of the findings in its range, at most 16.
Several framed things can overlap, and all are there.

### In the hunt

The catalog is applied by the **host, when the hunt of a file is over**. The hunt plugin knows nothing of it, no message has it, and the nodes of the store are those that they were. What gets a name is only in the report (hunt-report.md), so `parse`, `scan`, and a hunt
that is about one parse (`--dump`, `--depth`, `--raw` and `--judge`) have none. If the time was up, no names are looked for.

13. **What begins somewhere known.** The file itself and each content of kind `entry` that was looked at is asked about if no finding begins where it does; memory that a source gives is no file. All rows are tried: a row fits **by its bytes** if one of its tags does, with the start as that
    of the format, the file or entry as the space, and every required check passed; and **by its extension** if the name, without its folders and with ASCII letters made small, ends with a point and one of the extensions, and has something before it. If no format fits by its bytes, those that have tags are taken out: their marks are known, and are not there. Of the formats that fit, those by
    bytes come before those by extension alone, then those that fit by both, then those whose longest fitting pattern has more bytes, then the names in the order of their bytes. The first gives **one** named thing for the whole range. Its `evidence` is `bytes`, `extension` or both. `also` has
    the names of the others that fit by bytes too, or by the extension if that is all there is: at most 8. If the first fits only by its bytes, and the extension belongs to others, there is `name-disagrees`, too, and `by_name` is the first of those.
14. **What begins anywhere.** In the file itself, or the region of memory, the tags of the rows with `sweep` are looked for in each range that no `sure` or `likely` finding covers, as a sweep with `align` 1 whose space is that range. A named thing goes from where the format would begin to the end of
    its range, with the evidence `bytes`. A format is named once at a place, and not where rule 13 named the file so. At most 100 of a format are kept in a file, in the order of their places in the ranges; the others are counted, and hits that follow each other at one place once. Contents are not searched.

Then the frames of what has a name are looked at, in the order of their places. If the first row of a format that fits has none, the first with one is taken.

Neither of them hides or explains anything: the findings, their numbers and the map are the same as without a catalog.

## Relating findings

Some models are several files. When a folder or a container is done, the host makes a **list** of what is in it and has the plugin `hunt` parse that, with the profile `relate`. The plugin makes a node of the kind `group` for each
file that others belong to. A folder and an archive with the same files give the same groups, and a list says nothing about files that nobody looked at.

What belongs together is what the `claims` of a format say (manifest.cddl). There are four ways, and that files are neighbours is none:

| `by` | Example | Members |
|---|---|---|
| `names` | an index names its shards | the files that fields of the anchor name: a member's *role* is the field, and its value the name, as in unipath.md, "References to other files" |
| `pattern` | `model.param` and `model.bin` | the files whose names fit the member's pattern, only if the claim has `by-name` |
| `parts` | `model-00001-of-00003.gguf` | the files with the same beginning, the same number of parts and the same format, if the claim has `parts` |
| `id` | two disks of one volume group | the files whose formats have the same group in their roots, only if the claim has `by-id` |

In a claim with `by-name`, a role is a word for the member, and never a field that is read. In a pattern, `*` is any text without a `/`, `**` any text, `#` a digit, and `<stem>` what the `*` of the anchor stands for. It is
compared with the name from the folder of the anchor on, and the anchor's own name has to fit `anchor`. For names it doesn't have to, because models are renamed.

A claim with `by-id` names fields of the root of the format: `id`, what this one is called, a text; `group`, the text that all of them have; `needs`, the list of the ids of all; and `age`, a number that is higher in what was written later, or null. Names of files say nothing here. Its `anchor` is `*`, without members.

### The list

The source is a row of Values, one behind the other. First comes one for each format in the list that has claims, then the files in the order of their paths:

    row    = ["claims", format: tstr, [+ claim]] / ["file", path: tstr / bstr, formats: [* tstr], names: [* [role: tstr, name: tstr]] / null, ? [+ id]]
    claim  = [anchor: tstr, members: [* [role: tstr, pattern: tstr]], required: [* tstr], by-name: bool, parts: tstr / null]
    id     = [format: tstr, id: tstr, group: tstr, age: uint, needs: [* tstr], inside: bool]

- `path` is the way from the folder or the container, with `/`, and without a `./` in front. An entry with the name of an earlier one is left out, and so is a folder. A link is in the list as a file without formats: it is there, though nobody looked at it.
- `formats` are the names of the findings for the whole file that are not weak, and what they are on. If only zeros are behind a finding, fewer than 4,096, it is one for the whole file, too: GGUF fills its last tensor up.
- `names` are the distinct texts in the fields that the claims of its formats name, from all nodes of the file. `null` says that they were not read: the file is longer than 64 MiB, or has more than 100,000 nodes.
- `parts` is the `name` of the claim's `parts`.
- `id` is there for each finding in the file that isn't weak and whose format has a claim with `by-id`, wherever in the file it is, and also for those in the parts of a disk (what a format with a `dev+` driver divides), however deep: these are `inside`. `age` is 0 if there is none. A part of a disk has no name and is only in the list if it
  has an id; its path is `(part N)`.
- A list has at most 65,536 files, and is at most 16 MiB long. What is behind that is not related, and the report says how many files that are.

### The groups

For each file, in the order of the list, and for each of its formats that has claims, all claims together make at most one group. Its value is

    {format, anchor: uint, by: [+ tstr], members: [* uint], missing: [* [role, name]], outside: [* [role, name]]}

and `left: {members, missing, outside}`, with `copies` if there are more, for what is behind the first 1,000 members or copies and the first 100 names of a kind. Files are given by their number in the list, from 0, without the `claims` rows.

1. **Names.** A name is a path from the anchor's folder. If the member's pattern begins with `<stem>`, the stem is put before the name, and the anchor has to fit. One that begins with `/`, has a `..` or a `\` in it, or is a URL leads out: it goes to
   `outside`, and nobody follows it. One that is in the list is a member. Any other is missing if
   the anchor fits, and says nothing if it doesn't: names in a file of an OCDBT database begin at the database, and only its manifest is at that place. Empty names say nothing.
2. **Pattern.** Every other file that fits is a member. If there is none for a role in `required`, the pattern is missing, with the stem in its place.
3. **Parts.** The group belongs to the first part that is there. The others are members, and a number from 1 to the count that is not there is missing. A number above the count, or a count of 0, is no part.
4. **Ids.** All ids with the same format and group make one group, and its value has the `group`. If an id is there more than once, a volume was copied, and nobody knows which one is right: `copies` has the files of all of them, and they are no members. The group belongs to the first file whose id is there once, or if there is none, to the first copy; the other files are members.
   What it needs is what the one with the highest `age` says, the first of these. An id among them that is nowhere is missing, with the role `id`. If all ids are `inside` one file, there is no group: the parts of that disk have one of their own.
5. Without any member, missing or outside name, or copy, there is no group. A file can be in several groups, and a group never hides it.

### Volumes of a group

A volume of a disk group can lie on several disks, so that no file has it. If a group by `id` is complete, with nothing missing and no copies, and the parser of its format takes `volumes` (step-contract.md, "What the user gives beside the file"), the host opens it once more:

- A volume is searched if each disk has an error for its name, or doesn't name it. If one disk has all of it, it was searched there.
- Its path is the one on the first disk of the group that names any. This disk is opened with all others as `volumes`, in the order of the group, and the host hunts in the bytes of the volume as in a file without a name.
- All volumes of a group are one parse, so the limits of a hunt are for the group, and each group has its own.
- A disk is a finding that isn't weak, in a file or in the parts of a disk in it. Those in memory, or in what a source has names for, are left out: nobody could open their paths once more.
- A group in a volume is related, but not opened.

A disk whose root says what is `missing` has these ids in the message about a volume whose bytes are `truncated`. Its own file can be cut, too, so it only says that the rest can be there.

### Four cases

**Shards.** `safetensors_index` has the claim `["*.safetensors.index.json", [["shard", "*.safetensors"]], [], false, null]`. The list:

| | path | formats | names |
|---|---|---|---|
| 0 | `llama/model-00001-of-00002.safetensors` | `safetensors` | |
| 1 | `llama/model.safetensors.index.json` | `safetensors_index` | `shard`: `model-00001-of-00002.safetensors`, `model-00002-of-00002.safetensors` |
| 2 | `llama/other.safetensors` | `safetensors` | |

One group: anchor 1, by `names`, member 0, missing `model-00002-of-00002.safetensors`. File 2 fits the pattern, but the index doesn't name it, so it is in no group.

**Two files with one name.** `ncnn` has the claim `["*.param", [["weights", "<stem>.bin"]], ["weights"], true, null]`. With `a.param`, `b.bin`, `b.param` there are two groups: anchor 0 with the missing `a.bin`, and anchor 2 with the member 1.

**Chunks.** `zarr` has the claims `["zarr.json", [["chunk", "c/**"]], [], true, null]` and `[".zarray", [["attributes", ".zattrs"], ["chunk", "#**"]], [], true, null]`. With `t/c/0/0`, `t/c/0/1`, `t/zarr.json`, `u/.zarray`, `u/0.0`, `u/notes.txt` and
`zarr.json` there are two groups: anchor 2 with 0 and 1, and anchor 3 with 4. The last file is the metadata of a group without chunks of its own, so there is none for it. A chunk that isn't there is no loss in Zarr: it has only the fill value. So nothing is
`required`.

**Disks.** `lvm` has the claim `["*", [], [], false, null]`, and in the manifest `by-id` with `uuid`, `seqno`, `group_uuid` and `volumes`. The disk `a.img` has the volume A, `b.img` is a disk whose second part is B, and both say that the group G has A, B and C. There is one group: anchor 0, by `id`, member 1, missing C. The parts of `b.img` have a group, too: B, without A and C, since a list
says nothing about what is outside of it.

## Recording

`--record` writes the steps of the hunt plugin like those of any parser, with the replies in their inputs. The judge steps of other plugins are recorded in the files of those plugins, each
judge in a context of its own. A probe that stands in for a judge is not recorded, as probes are not.

## What a format is called

**The name of a format is the name of its identification entry**: the plugin's id, or the profile's name. unipath uses it in `ns+NAME` and `dat+NAME`, and a hunt reports it.

- **A name is unique** over all plugins, profiles and bundles that a host loads, and so is an **alias**. What comes later with a name that is taken is not loaded, and `pparse plugins` says so: a plugin with its
  profiles, a profile alone, or a whole bundle. The messages are `name NAME of plugin ID is already taken`, `profile NAME of plugin ID is already defined`, `name ALIAS of profile NAME of plugin ID is already taken`, and for a
  bundle the last two without `of plugin ID`.
- `aliases` keeps the old names after a change, since reports and paths have them. A host finds the entry by an alias, and writes the name.
- `mime` is the MIME type, one `type/subtype` of `a-z 0-9 ! # $ & ^ _ . + -`, up to 127 bytes. It is only there if the type is registered with IANA or in wide use, with the source of that in the plugin's code or the
  bundle's recipe. It is never made up, and never used to choose a parser.

`safetensors` is the name of a format; so is `tflite`, a profile that `flatbuffers` opens. `application/octet-stream` says nothing and is never given as `mime`.
