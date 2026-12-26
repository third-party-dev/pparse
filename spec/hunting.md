# Hunting: tags, sweep, judge, stats

`pparse parse` asks what a source is. A **hunt** asks where in a source something begins, where it ends, and how sure that is. This file has what hosts and
plugins need for it: the tags in a manifest, three requests, and the rules for names. The schemas are in [cddl/manifest.cddl](cddl/manifest.cddl) and
[cddl/step.cddl](cddl/step.cddl), the shared cases in [vectors/hunt.json](vectors/README.md).

A hunt is a parse like any other. Its parser, the *hunt plugin*, owns the range that is searched (the **space**, which is the span of its node), and has the
policy: what to look for, what to skip, what to report. The host finds tags and calls other plugins for it. Formats say how they are recognized.

    hunt plugin --sweep--> the host finds tags --> hunt plugin --judge--> the format's plugin answers for each hit

**Only a hunt may send these requests.** In any other parse, `sweep`, `judge` and `stats` are an invalid output (host-semantics rule 1), with the error `unsupported` and the message
`sweep, judge and stats are only for a hunt`. A host that cannot hunt refuses them always.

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

## Requests

`range` and all offsets are absolute in their source, as everywhere. The range has to be in a source that the node was given, or the output is invalid (host-semantics rule 3).

### sweep

    ["sweep", id, range, tags, align, max]   ->   ["sweep", [[entry, tag, offset, passed, unknown], ...], next]

Finds tags. `tags` is `null` for all that the host knows, or a list of `[entry, tag]`; one that the host does not know is left out without an error, since plugins can be missing. `align` (1 or more)
is the step for the start of a format, counted from the start of the asking node's span, on top of the tag's own; it says nothing about tags with `at: null`. `max` is from 1 to 65,536.

- A hit has its *pattern's first byte* at `offset`, inside the range. The rest of it, and the fields of its checks, may be outside. So ranges that touch neither miss a hit nor
  give one twice. The space for the checks and for the start is the asking node's span, not the range.
- `passed` and `unknown` have one bit for each check, the first check being bit 0. No bit is set for one that failed.
- Hits are in order of offset, then entry, then tag, by the bytes of the names.
- **A reply ends** with the last hit at an offset once it has `max` hits or more, or after 67,108,864 bytes of the range, or at the end of the range. `next` is the offset to go on from,
  or `null` if the range is done. All hits at one offset are in one reply, so it can have a few more than `max`. It can have none and still a `next`.
- Bytes that cannot be read match nothing. If the source ends inside the range, `next` is `null` there.

The number of bytes is a constant of the contract, and so is the order. Every host gives the same replies.

### judge

    ["judge", id, range, hits]   ->   ["judge", [verdict, ...]]

Asks the plugins of 1 to 256 `hits`, `[entry, tag, offset]` each as a sweep gave them, about the space `range`. One verdict per hit comes back, in the same order:

| Verdict | Meaning |
|---|---|
| `["no"]` | it is not this format |
| `["undecided", reason]` | nobody can say |
| `["candidate", start, length, end, checked, part, evidence, variant]` | this could be it |

| Field of a candidate | Meaning |
|---|---|
| `start` | where it starts, inside the space |
| `length` | the widest that it can be, up to the end of the space |
| `end` | `"exact"`: the end was found and checked. `"claimed"`: a header says so. `"open"`: not known |
| `checked` | it is valid for this many bytes from `start`, at most `length` |
| `part` | a piece that another of the same entry can continue |
| `evidence` | 1 to 16 words that say why, such as `"end-record"` |
| `variant` | a word for the version or kind of the format, or `null` |

A **word** has 1 to 32 characters from `a` to `z`, `0` to `9`, `-` and `.`. It is chosen by the plugin and never text from the file.

- **The judge step** is an ordinary step on a context that is thrown away afterwards, as a probe is ([identification.md](identification.md), "The probe step"). The first input has the state
  `["judge", tag, offset]`, the entry's fixed state in full, and the space as its span with its end. `live` and `save` are false. The plugin asks for `bytes` inside the space, in at most 8 steps and
  256 KiB, and answers `done` with the verdict as its state.
- **A verdict depends on one hit and the bytes, and on nothing else:** not on other hits or their order. So neither the size of a batch nor a second judge at the same time can change it.
- **The end is only a claim if the bytes are not there.** A header whose length goes past the space gives a candidate up to the end of the space, `claimed`, and not `no`.
- **By a probe** (`"judge": "probe"`): the host runs the probe over the range from the format's start to the end of the space, with an empty name. `true` is
  `["candidate", start, length to the end of the space, "open", 0, false, ["probe"], null]`, `false` is `["no"]`, and `null` is `["undecided", "probe"]`.
- **The host answers for the plugin** in these cases, always with `undecided`: `"unavailable"`, an entry or tag that is not there, or that has no judge; `"trap"`, a trap; `"limit"`, too many steps or bytes;
  `"invalid"`, anything else that a judge step may not answer, such as ops, another request, `failed`, or a candidate that breaks the rules above.

### stats

    ["stats", id, range, block]   ->   ["stats", counts, next]

Counts bytes. `block` is from 256 to 16,777,216. For each block of the range, the last being shorter if it has to be, `counts` has 1,024 bytes: how often each byte value from 0 to 255 is in it, as u32
little-endian. A reply has at most 256 blocks and covers at most 67,108,864 bytes, but at least one block. `next` is as for a sweep. Bytes that cannot be read are not counted. What the numbers mean is for the hunt plugin.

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
