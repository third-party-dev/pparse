# The report of a hunt

`pparse hunt PATH... --as json` writes one JSON object in each line, a **record**. The schema is `cddl/report.cddl`. A program that reads it skips
records and fields that it does not know; what exists keeps its meaning as long as `version` in the first record is 1.

## Order and numbers

The first record is `hunt`, with the version of the report and the parsers that were there, and the last is `end`, with the sums. A report without
`end` was cut off. Between them are the records of the walk, each before those of what is in it.

A file, a folder and everything else that the walk comes by has an `id`, counted from 1. What is in a file has the file's id, a point and a number of its
own: `13.2`. `parent` is the id of what it was found in, and is missing for what was named in the command. The walk goes through a folder in the
order of the names' bytes, so two hunts of the same files with the same plugins give the same report, however many jobs there were.

Links are not followed, and devices, pipes and sockets not opened, unless they were named in the command; they are `other`. What can't be read is
`unreadable`, with the reason, and the exit code is then 1.

## Findings and contents

A `finding` is a format in a range of a file or of a content; hunting.md says what `confidence`, `end`, `evidence`, `on`, `also` and `variant` are.
`offset` counts from the beginning of the file or content that `parent` names. `parser` is the plugin and its version. `named` lists the formats that the name of the
file or content stands for, where the finding is all of it and is none of them.

A `content` is what a container holds, or a piece behind or between its parts (`kind` is `entry`, `gap` or `rest`). `offset` is there if its bytes
are a part of the finding's as they are, and `length` if they could be read. `same` is the id of an equal content, and what was found in that is not
repeated. `not_examined` is there if nothing was looked for in it, for the reason `error`; with an `error` alone, only the first `length` bytes were there.
`stopped` is there if the search in it ended before its end, for the reason it gives: `limit`, when a hunt may not read more of a mapped source. It can have findings then, and there can be more. `not_examined` of `end` counts these, too.

`left` counts what is not in the report: contents behind a `limit`, findings for which there was no `memory`, or files that did not fit into the `list` for the groups. A name that a group misses can be one of those.

A name is text, or if it isn't UTF-8, an object with its bytes: `{"base64url": "Y2Fm6S56aXA"}`.

## Names from a catalog

A `named` record is about something that no parser read, and that a catalog has a name for (hunting.md, "The catalog"). It isn't a finding: it has no `id`, and the map doesn't count it. `parent` is the file or content that it is in, `offset` counts from there, and `length` goes to
where the next finding or the file ends, which says nothing about the format, unless there is a frame. `format`, `title` and `mime` are from the catalog, and `evidence` is one or two of `bytes`, `extension` and `name-disagrees`. `path` gives the bytes, and no parser. The records come after the findings of their file or content.

If the format has a frame (hunting.md, "Frames") that says something about these bytes, the record has `confidence` and `end`, too: `sure`, `likely` or `weak`, and `exact`, `claimed` or `open`. Then `length` is where the frame ends, or if `end` is `open`, as above. The words of the frame come after those in `evidence`:
`size`, `chunks`, `table`, `mark` or `cut`, and `sum`, `sum-of-header`, `sum-wrong` or `sum-not-tested`. `holds` has the ids of the `sure` and `likely` findings of the file that lie inside, at most 16; it is only there for what lies in the file itself, and not for what is in a content.

The tree says `framed` instead of `named`, then the confidence, the length if it isn't all of the file or content, `cut` and `a sum is wrong` if so, and how many findings it holds. The list has `framed` and the confidence in the fourth column.

`catalogs` in the first record has the id and version of each catalog, and is missing without any. With one, `end` counts the `named` records, and in `named_more` what was more than is kept.

## Memory and other sources

What a [source](source.md) gives is a `source` record, and like a folder it has records in it: a `region` for each piece of memory that was hunted, in the order of the addresses, and a `skipped` for
what was not read. These records, and the fields named here, are only in the report of a hunt that was given a source or a limit of time.

- A `region` has the `address` of its first byte and a `size`. Ranges of the map that touch are one region, and `parts` then lists them, with their labels; `name` is the first label. A region in which
  something could not be read is several, with the ids `13`, `13:2`, `13:3`. A gap between two regions, where the map has nothing, has no record.
- Every address is text in hexadecimal, `"0x7f1200000000"`, since not every reader of JSON has integers of 64 bits. A `finding` and a `range` in a region have an `address` beside the `offset`, which
  counts from the beginning of the region.
- `stability` is what the source says of itself. In one that is `moving`, `read` says when the region was read, in seconds since 1970: the memory can have something else there now. `state` counts how often the hunt saw that
  a source that is `watched` or halted had changed, and is missing for 0: findings of two states are not of one moment.
- `partial` is there if the map or the list has more than the host takes.
- A source that holds names has a `file` for each instead of regions, with the name as the source gives it, and a `path` that is its locator: `s3:bucket/models/a%20b.zip`. One that can't be read is `unreadable`, as in a folder. What is a link, or neither that nor bytes, is `other`, with the `kind` `link` or `special`.
- `skipped` says `why`: the source calls the range `unreadable` or `unsafe`, a read of it failed (`error`), it was not among the ranges that were asked for (`range`), or the `time` was up. It has
  an `address`, or for the end of a file an `offset`, or for a file that nobody began with a `name`. Findings that were not complete when the time was up are not in the report, and what is behind the first of them is skipped, too.
- `end` has the number of `regions`, and `not_read` counts the `skipped` records.

`path` of a region or a finding in it is the locator and a slice whose offset is the address: `dump:/tmp/core#dat+slice:/?offset=139715286142916&length=121#ns+zip:/`.

## Groups

A `group` says which files belong together: hunting.md, "Relating findings", says when. Those of a folder that was named come behind all that is in it, and those of a container behind its contents; `parent` is the id of that folder or finding. `anchor` is
the id of the file that the others belong to, `members` are the ids of those, `missing` the names that are not there, and `outside` those that lead out of the folder or container. Nobody follows these. `members_left`, `missing_left` and
`outside_left` count what is not listed. `group` is the id that all have, if they belong together `by` `id`, and `copies` are the ids of files that have the same id as another, so that none of them is a member. A group is said about files that have records of their own; it never takes the place of one.

## Volumes on several disks

A `volume` is a logical volume that no disk of a complete group has alone (hunting.md, "Volumes of a group"). It is like a `file`: findings, ranges and names have it as their `parent`. `parent` is the folder or file that the group is in, and `id` is that of the parent with a colon and a
number, `13:1`. `path` is the volume on the first disk, and `volumes` the paths of the other disks: `path` and those of all that is in it need them, as in `pparse get PATH --volumes DISK`. `error` says why it wasn't read, and then there is no `size`. Without one, nothing else is said about
a volume in which nothing was found. The volumes come behind the groups of a folder, or behind all other records of a file.

In the tree and the list, a line in front of the volumes names the disks and says that `--volumes` is needed.

## Paths

`path` is a unipath (unipath.md) that gives what the record is about, with the plugins of the report: `pparse get PATH` opens it. For a content it gives the
bytes. A finding that isn't all of its parent goes through `dat+slice`. A format whose plugin has no `ns+` driver is opened with `ns+pparse`.

The last part can say why it is a finding, in keys that a reader of paths ignores:

- `hint.by`: the evidence.
- `hint.end`: how the end is known, if it isn't exact, or `cut` if something is missing.
- `hint.also`: the formats, if several fit.
- `hint.name`: what the name says, as `named`.

`is.variant` is added if the finding has a variant. By default these keys are there only where something isn't plain: the end isn't exact, the
finding is weak, several formats fit, or the name says something else. `--reasons always` gives them for every finding, and `never` for none.

## The map

The `range` records of a file come after its findings, and cover each byte exactly once:

| kind | a sure or likely finding | a weak one | looked at |
| --- | --- | --- | --- |
| `explained` | yes | | |
| `suspected` | no | yes | |
| `unexplained` | no | no | yes |
| `not-examined` | no | no | no |

`resembles` says what the bytes of a range look like that is not `explained`, if the hunt has a hint (hunting.md, "What nothing explains") and the range has 16,384 bytes or more. It's no finding. In a tree of several files or regions, those without a finding are left out, but with `--map` not those that have a hint.

`by` has the ids of the findings there, at most 16. Only findings in the file itself count, not those in its contents. An empty file has no range.
