# The protocol of a session (version 1)

One session holds one parse. A shell starts `pparse-view connect FILE` and speaks over its stdin and stdout; the end of the input ends the connection. All connections to the
same file have the same session: a process behind a socket in `$XDG_RUNTIME_DIR/pparse-view` (or `$PPARSE_VIEW_RUN`), a folder that only the person can open. The first one
starts it, and it ends 20 seconds after the last one has gone. A file that has changed since, or another `--parser`, has a session of its own. `pparse-view serve FILE` is a
session that nobody else can join; it ends with its input. `pparse-view ask FILE` takes the
same requests as lines of JSON, to try them. The code is the reference: `rust/src/{frames,server,session,rows}.rs`.

## Frames

`length (u32, little-endian, counts what follows) | kind (u8) | body`. Kind 1 is JSON. Kind 2 is JSON with bytes: `length of the JSON (u32) | JSON | bytes`.
A frame from a view is at most 16 MiB. What is not a frame ends the connection.

A request is `{"id": 7, "view": "tree-1", "ask": "rows", ...}`; ids only go up. The answer is `{"id": 7, "ok": ...}`, `{"id": 7, "error": "text for people"}` or
`{"id": 7, "cancelled": true}`. Requests are answered one after the other. Whole numbers beyond 2^53 are text, in both directions.

**Node**: `[id, generation]`, good for this session only. **Layer**: the id of the source; `depth` is the number in `L2`. **Range**: `[offset, length]`.
**Row**: one line of the tree. Nodes that only hold another one are folded into it, for all views alike.

## Requests

| `ask` | With | Answer |
|---|---|---|
| `attach` | `again`: try once more to open the file | `protocol`, `file`, `root` (row), `selection`, `unidentified` (why it is shown as plain bytes), `skipped` (plugins and bundles that do not load), `kept` |
| `open` | `path`, `parser` | as `attach`; only if no file is open |
| `rows` | `node`, `start`, `count` (at most 1000) | `total`, `rows` |
| `path` | `node` | the rows from the root to it, each with its `position`; `positions` for `go` |
| `explore` | optional Explorer `node`, `start`, `count` (capped at 1000), `fold` (`auto`, `/`, `.`, `both`, `none`) | `total`, `entries` with `id`, `kind`, `name`, `full`, `unipath`, `row`, `occurrence`, `children`, `mount`, `fold`, `size` |
| `locate` | parse or Explorer `node`, or `unipath` (string or list of parts), optional `fold` | `path` of Explorer entries and their `positions` |
| `breadcrumb` | `node` (parse node) | `parts`: root-to-node entries with `label`, `unipath`, `node` and `virtual: false` |
| `address` | `node` | `path`: the unipath, which `pparse get` takes |
| `find` | `text`, `open`: open closed nodes first | `found` (nodes, at most 10,000), `total`, `before` (those above the selection), `closed` (nodes that were not searched) |
| `fold` | `all`: every node is a row | `all`; `folded` is told to all, and rows are to be asked for again |
| `notes` | | `notes`, each with its `state` (`here`, `closed`: not opened yet, `changed`) and where it is `here`; `unsaved`: why notes are not saved |
| `note` | `title`, `text`, `tags`; `note`: the id of one that is there | the note. Without `note`, a bookmark of what is selected |
| `unnote`, `visit` | `note` | deletes it; selects the same layer, side and range as when it was made |
| `export` | `path`, `hash`, `bytes` | for the shell only. `saved`, `notes`, `bytes`, `sha256` |
| `file` | `path` | for the shell only: the file of an export that was opened without it. `refresh` is told to all |
| `save` | `layer`, `range`, `path` | `saved`. For the shell only, which must not pass it on from a view |
| `node` | `node` | `row`, `nodes` (all that are folded in it, with `fields`), `starts` (where it starts in each frame around it) |
| `load` | `node` | `row`, when its parser has run |
| `bytes` | `layer`, `offset`, `length` (at most 64 KiB) | bytes, with `end` (if known), `short`, `why`, `holes` |
| `search` | `layer`, `what` (text, `"quoted text"`, `50 4b ?? 04` or `0x504b`; at most 1000 bytes), `from`, `until`, `back` | `at` (or null), `length`; `text` or `bytes`: how it was read; `missing` if not all bytes could be read. If `next` is there, a turn of about 100 ms was over: ask again from there |
| `overview` | `layer`, `offset`, `length` (without them all of it), `width` in pixels, `lanes` | `lanes`: for each level blocks `start`, `end`, with a row, or `into` (the layer made from it), or a count if they are too narrow to be drawn alone; `more`: deeper lanes; `gaps`, `unexplained` (`count`, `bytes`), `closed` (nodes not opened yet), `end` with `known` |
| `gap` | `layer`, `from`, `back`, `least` (bytes), `zeros`: also those with zeros only | the next `range` that no row explains, or null, and the node `around` it; `next` as in `search`, `passed`: how many were passed over for being zeros |
| `fields` | `node` | `fields` of the row, with the bytes that each was read from: `i`, `node`, `name`, `path` in the value (null for bytes in no value, such as a checksum), `key`: the line of the value, `value`, `layer`, `range`. Empty if the parser doesn't say. Nothing of it is in the parse or in an export |
| `fields` | `on` | whether parsers are asked for them; told to all as `{"tell": "fields", "on": ...}` |
| `field` | `layer`, `offset` | the `field` that has this byte, or null, with its row: `node`, `name`. Looks at the node around the byte, at its neighbours, and for 50 ms at the other nodes there |
| `claims` | `layer`, `offset` | the rows that have this byte, narrowest first, and where the `next` one starts |
| `select` | `node`; or `node` and `field`, a number from `fields`; or `layer`, `offset`, `outward` (so many rows up the tree from the innermost, of those that have this byte; after the outermost the innermost comes again); or `layer`, `range` | the selection. With `follow` it is by nobody, so that the view that asks goes there, too |
| `step` | `by` (-1 is towards the file) or `to` | the selection |
| `go` | `positions` from the root | the selection; opens what is on the way |
| `layers` | | all layers with their codecs and inputs; `closed`: how many nodes were not opened, which can have more |
| `measure` | `layer` | `end`, after decoding all of it |
| `keep` | `data` (at most 64 KiB; the views in a terminal use it) | `attach` of the same view gives it back |
| `cancel` | `request` | none. It overtakes the others. While the file is opened, it stops that for all |

## Told to all

`{"tell": "selection", "selection": ...}`, `{"tell": "changed", "row": ...}`, `{"tell": "progress", "read": ...}` in long work, `{"tell": "opened"}` after another attempt to open,
`{"tell": "notes", ...}` as the answer to `notes`, and `{"tell": "refresh"}`: attach again.

The selection includes `address`, the canonical unipath for its row, or null when unavailable.

The selection: `count` (goes up; drop an older one), `by` (the view), `node`, `at` (the byte that was clicked), `active` (which layer of the trail is shown), `trail` (from the
file to the selected bytes: `layer`, `depth`, `range`, `end`, `codec`, `frames`), `field` (with the link `field`), and `link`:

| `link` | The marked bytes are |
|---|---|
| `exact` | those of the node |
| `frame` | those of the node around a byte that no node has for its own |
| `encoded` | what the next layer was made from |
| `field` | those that a value of the node was read from |
| `range` | what somebody marked |
| `none` | of the frame around a node without bytes |

## Notes and exports

Notes are saved in the person's data folder (`~/.local/share/pparse-view/notes`, or `$PPARSE_VIEW_DATA/notes`), under a name made from the file's length and samples of its
bytes. So they are found again if the file is moved or renamed. Nothing is written beside the file.

`NAME.pparse-session` is a zip: `about.json` (name, length, sample, perhaps SHA-256, versions of the parsers), `parse.cbor` (the dump, with the name in place of the path),
`notes.json`, `views.json` (the selection), and `bytes/LAYER-OFFSET` if asked for. `serve` opens one like any file, with its file if that lies beside it.

Explorer IDs are session-local arrays of a parse-node ID, a kind and a list of
prefix segments. A stale parse node makes the ID invalid. Virtual folders and
the node-tree entry have null unipaths. Each entry's row points to a parse node.
A mixed parser root exposes node-tree and its namespace as siblings. node-tree
contains all parse children in their original order. Namespace pages contain
named objects and display folders. Occurrence badges carry index, total and current.

Locate searches the current store and opens closed branches whose existing
addresses prefix the requested address. It reports a missing location without selecting
anything. Its search is limited to 5000 expanded scopes and 64 levels. A match
in the namespace takes precedence over a parse-row appearance.


A fold with an object at its prefix includes an `objects` count and a `row`
for the latest object at that prefix. Expanding the fold lists every associated
object as well as its child folds. The fold itself keeps a null unipath.

Namespace pages report the effective `fold` and a `partial` flag. Auto samples
at most 256 names with a 50 percent threshold. Archive defaults consider slash.
Other namespaces consider slash and dot. An estimated trie larger than 32 MiB
uses flat grouping and sets partial. The cache holds at most eight namespace
and folding combinations.
