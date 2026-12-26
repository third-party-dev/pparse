# The protocol of a session (version 1)

One session holds one parse. A shell starts `pparse-view serve FILE` and speaks over its stdin and stdout; the end of the input ends it. `pparse-view ask FILE` takes the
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
| `attach` | `again`: try once more to open the file | `protocol`, `file`, `root` (row), `selection`, `unidentified` (why it is shown as plain bytes), `kept` |
| `open` | `path`, `parser` | as `attach`; only if no file is open |
| `rows` | `node`, `start`, `count` (at most 1000) | `total`, `rows` |
| `path` | `node` | the rows from the root to it, each with its `position` |
| `node` | `node` | `row`, `nodes` (all that are folded in it, with `fields`), `starts` (where it starts in each frame around it) |
| `load` | `node` | `row`, when its parser has run |
| `bytes` | `layer`, `offset`, `length` (at most 64 KiB) | bytes, with `end` (if known), `short`, `why`, `holes` |
| `claims` | `layer`, `offset` | the rows that have this byte, narrowest first, and where the `next` one starts |
| `select` | `node`; or `layer`, `offset`, `outward`; or `layer`, `range` | the selection |
| `step` | `by` (-1 is towards the file) or `to` | the selection |
| `go` | `positions` from the root | the selection; opens what is on the way |
| `layers` | | all layers with their codecs and inputs |
| `measure` | `layer` | `end`, after decoding all of it |
| `keep` | `data` (at most 64 KiB) | `attach` of the same view gives it back |
| `cancel` | `request` | none. It overtakes the others. While the file is opened, it stops that for all |

## Told to all

`{"tell": "selection", "selection": ...}`, `{"tell": "changed", "row": ...}`, `{"tell": "progress", "read": ...}` in long work, `{"tell": "opened"}` after another attempt to open.

The selection: `count` (goes up; drop an older one), `by` (the view), `node`, `at` (the byte that was clicked), `active` (which layer of the trail is shown), `trail` (from the
file to the selected bytes: `layer`, `depth`, `range`, `end`, `codec`, `frames`), and `link`:

| `link` | The marked bytes are |
|---|---|
| `exact` | those of the node |
| `frame` | those of the node around a byte that no node has for its own |
| `encoded` | what the next layer was made from |
| `range` | what somebody marked |
| `none` | of the frame around a node without bytes |
