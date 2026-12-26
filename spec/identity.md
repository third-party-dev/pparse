# Identities: UUIDs for data, nodes and paths

An index that refers to things from many parses needs a key for each of them, and that key is always a UUID. What it is made
from depends on what the thing is:

| Thing | UUID | The same again when |
|---|---|---|
| **Data**: the bytes of an object, after decoding | version 5 of the text `sha256:HEX` (64 lowercase digits) in `NS` | the bytes are the same, in any file, at any time |
| **A node** of a parse | version 5 of the text `ID.GENERATION` (decimal) in the UUID of the parse | it is the same node of the same parse, also after its dump was saved and read back |
| **The parse** | version 4: random, minted by the host when a store is made | never |
| **A path** (a *locator*) | version 5 of the canonical path in `NS` | somebody writes a path to the same place |

    NS = uuid5(NAMESPACE_URL, "unipath:") = 3a4b0ef0-11e0-561a-9d6d-f414d8d502f9

- **Data is a fact.** Its identity is its content and nothing else. To hash a tensor costs reading it, so a host does it only when it
  is asked for the id, and remembers the digest while the driver lives.
- **Everything else is navigation**: files, archives, groups, streams, tensors' descriptions. A node's id says nothing about its
  parent, its place or its peers, because these can change, and because several paths can lead to one node. Parsing a file again
  gives new nodes. The store keeps the one UUID of the parse, and a node's id follows from it and its row: nothing is kept per node.
- **Small values** (a shape, a name, a number) are attributes of a node. They have no id.
- **A locator is not an identity.** It says where somebody looked, and what is there can change. It is useful as a key for the
  question "have I been here before?", and it costs no reading.

The hosts are `rust/pparse-core/src/identity.rs` and `python/thirdparty/pparse/identity.py`; the vectors they share are in
[vectors/identity.txt](vectors/identity.txt).

## The parse id

The command line mints one for each `parse` and `get`. `--parse-id UUID` gives it another, and `--parse-id none` leaves it out, for
dumps that have to be equal byte for byte. The environment variable `PPARSE_PARSE_ID` does the same; the option wins. A library
caller sets it on the store, or leaves it out, and then nodes have no ids. It is the third item of the header record of a dump
([store-dump.md](store-dump.md)) and the attribute `parse-id` of an XML document.

## Canonical paths

The parts of a path, as [unipath.md](unipath.md) reads them, written again in one way and joined with `#`:

1. A file is `file://` and its absolute path. A relative path starts at the current folder. Empty steps and `.` are left out;
   `..` stays, since what it leads to depends on links.
2. A web address has its scheme and host in lowercase, no port that the scheme has anyway, and a `/` if it had no path. The rest stays as it is written.
3. Other parts are `dat+CODEC:/` and `ns+FORMAT:/NAME`.
4. Bytes that are not `A-Z a-z 0-9 - . _ ~` are `%XX` with uppercase digits, but for `/` in a NAME.
5. Only the keys that choose something stay: `id.*` and the driver's own (`offset`, `length`), but not `id.occurrence=last`,
   which is the default. They are sorted as text. `is.*`, `hint.*` and `cred.*` are left out.
6. A `dat:/` without such keys is left out: it only holds checks.

## `pparse get PATH --id`

Prints a line for each id that the object has: `locator UUID PATH`, `data UUID sha256:HEX LENGTH` and `node UUID`. An object without bytes of
its own has no data line, and bytes that nothing has opened have no node line. If only some of the bytes are there, that is an error.
