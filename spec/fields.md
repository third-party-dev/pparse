# Fields: where a node's value was read

A parser puts `size = 1024` into a tar entry's value. The value doesn't say which bytes said so. A viewer that wants to know asks for it with the **fields step**,
for one node at a time. No parse has it in it: nothing about it is in the store, in a dump or in a recording, so a parse gives the same with it and without it.

The parser isn't run again. The plugin gets the node as the store has it (its kind, span and value) and says which bytes it came from, after reading only those few. That
holds for a node among 100,000 others under one parent, too: nobody has to walk through the others. `probe` ([identification.md](identification.md)) and `judge`
([hunting.md](hunting.md)) are steps of the same sort.

## Who is asked

A plugin that has the step has the role `fields` beside `parser` in its manifest. The **owner** of a node is the nearest node with a thunk among itself and those
above it: the one whose parser made it. The host asks the plugin of the owner's parser.

## The step

It is an ordinary step on a context that is thrown away after the answer.

- The first `Input` has the state `["fields", depth, kind, span, value]`: how far the node is below its owner (0 for the owner itself), and the node's kind, span (or null) and
  value. The span of the input is the owner's, with its end, and the fixed state is the owner's, in full. `live` and `save` are false. The node reference stands for nothing.
- The plugin may answer `wait` with `bytes` and `scan` requests inside the owner's span. The next `Input` has the state that the plugin returned, and the windows and replies for exactly
  those requests. A window is shorter than asked only if the bytes are not there.
- It ends with `done`. The state is null if the plugin can't say, or a list of **fields** `[name, path, span]`, in the order they should be shown.

| Part | Meaning |
|---|---|
| `name` | what the bytes are, for people: 1 to 200 bytes of text |
| `path` | what they gave in the node's value: text for a key, an integer for an item. Null for bytes that are in no value, such as a checksum or a signature |
| `span` | at least one byte, inside the owner's span |

Several fields may have the same path: a zip archive says the size of an entry twice. A field with a path holds what the value says. If a file says one thing in a header and another
in an extension that wins, only the extension has the path. What was computed, such as an offset, has no field.

Limits, the same on every host: 16 steps; 1 MiB of `bytes` and 256 MiB of `scan` ranges in all steps together; 4096 fields.

## What a host answers

The fields, or why there are none:

| Reason | When |
|---|---|
| `unsupported` | the node has no owner, or its plugin isn't there or doesn't have the step |
| `unloaded` | the owner has not been loaded, or its parser is still at it |
| `unknown` | the plugin answered null |
| `limit` | too many steps, bytes or fields |
| `trap` | the context trapped |
| `invalid` | anything else: ops, live output, another request, a range or a field outside the owner's span, a path that leads nowhere in the value, `again`, `failed` |

`pparse get UNIPATH --fields` prints them, one in a line: offset, length, name, path.

## The other way

From a byte to its field, a viewer asks for the fields of the narrowest node around the byte. Headers are often in no node: a tar entry's span is its data, and its header
lies before it. Then the neighbours are the nodes to ask, that is the children of this node that begin after the byte and end before it.
