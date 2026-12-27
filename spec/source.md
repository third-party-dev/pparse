# Sources

Status: version 1. The schema is [cddl/source.cddl](cddl/source.cddl), and the cases are in [vectors/source.json](vectors/README.md#source-vectors).

A **source** gives a host bytes that don't come from a file or a web server: the memory of a program, a debugger, a store of objects. It's the only part of
pparse beside the host that does I/O. A parser can't tell where its bytes are from, and never talks to a source.

A source is trusted code outside of the sandbox, so the user chooses it by name. **Its answers are not trusted.** They come from memory that somebody else
filled, or from a server, and the host checks each one.

## What a source offers

| Interface | Messages | Examples |
|---|---|---|
| **bytes** | `about`, `read`, and `map` where not all of it can be read | a dump, the memory of a program |
| **namespace** | `list`, and `open` for a name in it | a bucket, the programs that a debugger sees |

One handle can be both.

**Offsets are the source's own.** In memory, the offset of a byte is its address. All numbers are unsigned with 64 bits, and `offset + length` is at most 2^64 - 1, so the very last byte of an address space can't be read.

## Two ways to carry it

The messages mean the same in both, and the same cases test them.

**As a process.** The frames are those of [abi-v1.md](abi-v1.md), "RPC plugins": four bytes with the length, big endian, then one CBOR message in the profile of [cbor-profile.md](cbor-profile.md), over standard input and
output. A frame has at most 64 MiB, and the receiver checks that before it takes memory. What a source writes to standard error goes to the log of the host. A session is not that of a plugin: it can be cancelled, and it isn't killed at once.

**Embedded.** The source is a part of the host's binary, and each message is a call with the same fields and the same answer. `read` gets a buffer of the caller, writes into it from the beginning, and returns how many bytes there are, and the reason. For `cancel` there is a flag that
the source looks at between two blocks, or once a second. An embedded source can end the host by crashing, and nobody can stop it from outside, so `--version` names those that are built in.

## A session

Each request is an array that begins with its name and a number. The numbers of a session go up. **Each request but `cancel` gets exactly one answer:** an array with the same name and number, or an error. The host waits for it
before it sends the next request. Only `cancel` may come in between.

| Request | Answer |
|---|---|
| `["hello", id, version]` | `["hello", id, version, name, release, capabilities, schemes, at-exit]` |
| `["open", id, target, options, credentials]` | `["open", id, handle, kind]` |
| `["about", id, handle]` | `["about", id, length, stability, snapshot, block, align, speed]` |
| `["map", id, handle, snapshot, start, max]` | `["map", id, ranges, next]` |
| `["read", id, handle, snapshot, offset, length, unsafe]` | `["read", id, data, reason, message]` |
| `["list", id, handle, cursor, max]` | `["list", id, entries, next]` |
| `["cancel", id]` | none |
| `["close", id, handle]` | `["close", id]` |
| `["write", ...]` | reserved: `unsupported` |

Any request can be answered with `["error", id, code, message]`. The codes:

| Code | Meaning |
|---|---|
| `unsupported` | the source has no such request, version, option or kind of target |
| `invalid` | the request makes no sense: a handle that isn't open, a range that is too long |
| `not-found` | nothing has this name |
| `denied` | the target is there, and the source may not open it |
| `credentials` | it needs credentials, or others |
| `changed` | the snapshot is over |
| `unavailable` | the target is gone, or can't be reached |
| `cancelled` | as asked |
| `limit` | a limit of the source |
| `internal` | a fault of the source |

A request that a source doesn't know is `unsupported`, and the session goes on. A `message` is for people, and no program decides by it.

### hello

It comes first, and once. `version` is 1, in both directions. A source that doesn't speak it answers `unsupported`.

- `capabilities` are `read`, `map` and `list`, each at most once. A source has `read` or `list`. `map` needs `read`. The host doesn't ask for what isn't listed. **`write` is a reserved name. A source that lists it, or any other name, is refused.**
- `schemes` are what a locator for it begins with, in small letters: `process` for `process:1234`. A scheme that the host opens by itself (`file`, `http`, `https`, `data`) can't be one, or a source could take over ordinary files.
- `at-exit` says what becomes of the target when the source ends, whether it was asked to or not:

| `at-exit` | Meaning |
|---|---|
| `untouched` | the source changes nothing about the target |
| `resumed` | the source halted the target, or can have done so, and lets it go on |
| `left` | the target stays as the source left it, such as halted. The host tells the user so before it opens anything |

### open

`target` is `["locator", text]` or `["entry", handle, name]`, for a name that `list` gave. `kind` is `bytes`, `namespace` or `both`. The source never uses a number for a handle again.

- `options` are pairs of names and texts, from the user. The source refuses those that it doesn't know, since a wrong name could be about safety.
- `credentials` are null, or pairs of a name and bytes. **Credentials are nowhere else.** The host takes them from a file that the user names in the environment, `PPARSE_CREDENTIALS_SCHEME` (the scheme in capitals, with `_` for `+` and `-`), and never from an argument. The file has a line `NAME=VALUE` for each, up to 1 MiB in all; blanks around either, empty lines and those that begin with `#` don't count. If it can't be read or has another line, nothing is opened, and the message doesn't quote the line. They go to the source of that scheme and to no other. It refuses a locator with a user and password in it. No message, log, report, recording or unipath has them.
- A source opens what the user named and nothing else. A link that leads to another target isn't followed.

### about

| Field | Meaning |
|---|---|
| `length` | where the bytes end, or null if nobody knows. With null, the source has `map` |
| `stability` | `still`: the source holds the target, so nothing changes. If it has to let go, reads are `changed`. `watched`: it can change, and the source notices. `moving`: it can change, and nobody notices |
| `snapshot` | the state that the source shows, 1 to 256 bytes; null if and only if it is `moving` |
| `block` | how much to ask for at once: 1 to 16 MiB |
| `align` | a power of two, not larger than `block`: offsets and lengths of a read are multiples of it, but for the end |
| `speed` | `fast`, `network` or `slow` |

For a namespace that has no bytes, `length` is 0.

### map

The ranges that begin at `start` or after it, in order, at most `max`, which is 1 to 4,096. Each is `[start, length, state, label]`. `next` is the `start` for the next request, or null at the end.

- `state` is `readable`, `unreadable` or `unsafe`. **What no range covers is not there**, and isn't read.
- Reading an `unsafe` range can do something, such as change a register of a device.
- `label` is null, or text or bytes of up to 4,096, such as the file that was mapped there. It's a name to show, and never one to open.
- The first request has `start` 0. A source without the capability is readable from 0 to its length.

### read

The bytes from `offset` on. `length` is 1 to 16 MiB; if the speed is `slow`, it is no more than one block. **Fewer bytes than asked for always have a reason:**

| Reason | Meaning |
|---|---|
| `complete` | all of them: exactly `length` |
| `end` | the source ends behind them |
| `unreadable` | the next byte is there and can't be read |
| `unsafe` | the next byte is in an unsafe range |
| `changed` | the snapshot is over. There are no bytes |
| `cancelled` | as asked |
| `failed` | anything else, and `message` says what |

- **Zeros never stand in for bytes that are missing.** This is how a hole is told from an end, and an end from a fault.
- With any reason but `complete` there are fewer than `length` bytes.
- **The source refuses an unsafe range by itself,** also if the host asks for it. `unsafe` in the request is true only if the user allowed this range, by its offset and length.
- `snapshot` is the one of `about`. An answer never mixes the bytes of two.

### list

Up to `max` entries, 1 to 4,096, in an order that the source chooses: `[name, kind, size, modified]`. The first request has a null `cursor`, and `next` is the cursor for the next one, 1 to 4,096 bytes, or null at the end. A page can be empty and still have a `next`.

- **Names are bytes**, 1 to 4,096 of them, of any value. They aren't text, and no path: the host never opens a file of its own by such a name.
- `kind` is `bytes`, `namespace`, `both`, `link` or `special`. Only the first three are opened.
- `size` is null if the source doesn't know it, and `modified` is in seconds since 1970, or null. Both are hints.
- **The locator of an entry** is that of the namespace, a `/` if it doesn't end with one, and the name: letters, digits and `-._~/` as they are, every other byte as `%XX` in capitals, and a `/` at the end of the name as `%2F`. A source that has `list` opens it as it opens the entry. So what a report names can be asked for again, without the list.

### cancel

`["cancel", id]` has the number of the request that is running. That request is still answered: as `cancelled`, or as if nothing had been asked if it was just done. A `cancel` for a request that was answered means nothing.

### close

Closes a handle, and with it those that were opened through it. **With null, everything:** the source leaves the target as `hello` promised, answers, and ends. If its input ends without that, because the host crashed, it does the same by itself.

## Time

| `speed` | An answer has to come within |
|---|---|
| `fast` | 10 seconds |
| `network` | 60 seconds |
| `slow` | 300 seconds |

`hello` has 10 seconds, and `open` has 60, or the time of its parent's speed if that is longer. When the time is up, the host sends `cancel` and waits 5 seconds. If the answer comes, `cancelled` or not, the session goes on.
If it doesn't, the host sends `close` with null and waits 30 seconds. **Only then does it stop the process.** A bridge to a debugger that is killed at once could leave its target halted.
After this the session is over, and the hunt or parse goes on with what it has. The same goes for a source that ends by itself. The times are options of the host.

While it waits, the host keeps at most one frame that it didn't ask for, so a source that floods it only fills the pipe.

An embedded source gets the flag at the same moment. The host can only wait.

## What the host checks

A source that breaks one of these rules has given a **refused** answer. Nothing of it is used, the host ends the session as above, but without the `cancel`, and says which rule it was.

1. The answer is a message of the schema, with the name and number of the request.
2. `hello`: the version is 1. The capabilities and schemes are as above.
3. `open`: a handle that was not given before in this session.
4. `about`: `length` is a number, or the source has `map`. `snapshot` is null exactly if the source is `moving`. `align` is a power of two and at most `block`.
5. `read`: no more bytes than were asked for. `complete` has all of them, and every other reason fewer. `changed` has none. With `end`, the bytes stop at the length, if that is known. With another reason they don't go behind it. A `moving` source can't answer `changed`.
6. `map`: no more ranges than asked for. Each begins at `start` or after it, and where the one before it ends or later. None is empty or goes beyond 2^64 - 1, or beyond the length, if that is known. `next` is not before the end of the last range, and larger than `start`.
7. `list`: no more entries than asked for, and no cursor that was given before for this list. A request without a cursor begins a new list.

Some answers are right by these rules, and could still go on for ever or take all memory. For these there are **limits**, which are options: 1,000,000 ranges in a map, 1,000,000 entries and 65,536 pages in a list, 64 MiB of names and labels in either, 4,096 handles that are open. What is behind a limit is reported as not examined. It is no fault of the source.

**An error is an answer.** The session goes on after it.

## What the host does with it

- **Holes:** a range that is `unreadable` or not in the map is no end. The host never joins what is on both sides of it, and never calls a file cut because of it without saying that it was a hole.
- **After `unreadable`** inside a range that the map calls readable, the host can go on at the next multiple of `align`, and at that of `block` after 16 times in a row. The map was made before the read, so it can be wrong.
- **`changed`:** the host asks `about` again and begins anew with the region or file that it was reading, up to 3 times for each. What it kept of that from the old snapshot is dropped. What it had finished before stays: a report names the state that each region was read in, so that findings of two snapshots never look as if they were of one.
- **A `moving` source** is copied before it is judged: every check of a finding sees the same bytes, once read. The report says that it was moving.
- **A namespace** that is given to a hunt is like a folder. Each entry of the kind `bytes` or `both` is opened by its name, copied whole and closed, in the order of the list. If a part of it can't be read, or the time is up, it is reported as not read: a file with a hole would not be that file. Namespaces in it are not opened, and are reported.
- **`write`** is reserved. No host sends it, and no option of a host turns it on. If a later version defines it, it is a permission of its own that the user gives for one source. Parsers and the hunt never get it.
- **A source that is slow or far away** is copied, too, since a hunt reads most bytes more than once. Copies are in memory, or if they are large, in a temporary file that has no name; a region has a copy of at most 16 GiB. A region in which 65,536 reads failed is not read further. The report says so.
- **Ranges and time:** a sweep of slow memory can take days, so the user can choose ranges, and a time after which nothing more is read. What was copied until then is still judged. The report says what was not reached. That is a matter of the hunt; the protocol needs nothing for it.

## Four cases

Each is a session in `vectors/source.json`, with this name.

| | `file` | `bucket` | `halted` | `physical` |
|---|---|---|---|---|
| What | a local file, as a source | objects in a store | a program that a debugger halted | the memory of a machine that runs, over a slow bridge |
| Capabilities | `read` | `read`, `list` | `read`, `map` | `read`, `map` |
| `kind` | `bytes` | `namespace`, then `bytes` for each object | `bytes` | `bytes` |
| `length` | known | known for each object | null | null |
| `stability` | `watched` | `watched` | `still` | `moving` |
| `snapshot` | size and time of change | the version of the object | the number of the halt | null |
| `block`, `align` | 1 MiB, 1 | 8 MiB, 1 | 64 KiB, 1 | 4 KiB, 4 |
| `speed` | `fast` | `network` | `fast` | `slow` |
| `at-exit` | `untouched` | `untouched` | `resumed` | `untouched` |
| What it shows | the file is replaced between two reads: `changed`, and no bytes | pages, credentials that only `open` has, a name with bytes that are no text | labels, a hole between two ranges, a page that the map promised and nobody can read | a device in the map that is `unsafe`, and is refused also if asked for |

What was tried and is not needed: a request for the state of a halted target (resuming it ends the snapshot, and then a read is `changed`), several requests at once (a source that is slow is slow for each), and shared memory (a pipe moves more than a hunt can look at).
