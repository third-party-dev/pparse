# Unipaths: opening one object by its path

A unipath says which object a user means. It is a chain of URLs joined with `#`; each one is a dereference of
what the one before it gave, starting at a file:

```
file:///data/weights.tar.gz#dat+gzip:/#ns+tar:/model.safetensors#ns+safetensors:/layer1.weight
```

A host follows the chain when it is asked to and loads only what the chain goes through. Nodes do not know
their unipaths and the store keeps none. The chain can be given as one string or as a list of URLs. A `#` or `%` in a file name
is written `%23` or `%25` in a `file:` URL. The reference
implementations are `rust/pparse-core/src/unipath.rs` and `driver/resolve.rs`, and
`python/thirdparty/pparse/unipath.py`; `pparse get UNIPATH` is the command.

## Parts

| Part | Gives |
|---|---|
| `file:///dir/name` | The bytes of a file. Only as the first part. `file:/dir/name` and `file://localhost/dir/name` are the same. A first part without a scheme is a path as the file system spells it, without escapes; it may be relative. |
| `http://host/dir/name`, `https://…` | The bytes of a resource on a web server, read in byte ranges (`Range`), so only what is asked for comes. Only as the first part, and the URL is used as it is written. A server that does not serve ranges is an error. Its companions are named beside it, as for a file. A host may lack `https:` (the Rust host has no TLS) and says so. |
| `SCHEME:…` | Something that a [source](source.md) gives, such as the memory in a dump (`dump:/dir/core`). Only as the first part, and the source gets it as it is written. See "Memory". |
| `dat+CODEC:/` | The bytes a codec decodes from the object (`dat+gzip:/`). `id.*` chooses a stream when there are several; without it more than one is an error. |
| `dat+slice:/?offset=N&length=N` | A range of the object's bytes. |
| `dat:/` | The object's bytes as they are; a place to put `is.*` keys. |
| `ns+FORMAT:/NAME` | The object called NAME in the format. |
| `ns+FORMAT:/` | The object itself, read as the format. |
| `dev+FORMAT:/?id.KEY=VALUE` | A part of a disk: the child of the kind `entry` of the format's root whose value has KEY equal to VALUE, such as `dev+gpt:/?id.index=2`. More than one that fits is an error. |
| `dev+FORMAT:/` | The format itself: a table of partitions, whose bytes are the whole disk, or a disk image, whose bytes are the disk in it. |
| `ns+pparse:/I/J?id.parser=P&id.pversion=V` | A node by its child positions under a parser's root. `id.fixed` is the hex sha256 of the encoded fixed state, for a parser opened with one. |

CODEC and FORMAT are what manifests list in `unipath-drivers` (`dat+gzip`, `ns+tar`, `dev+gpt`), or for `ns` the name of a
profile (`ns+tflite`). In a URL, `%XX` is a byte. Query keys that begin with `id.`, `is.`, `hint.` or `cred.` are
filters; others belong to the driver, and a `~` before one of those is dropped. An unknown key is an error.

**Memory.** In what a source gives, an offset is an address, and there are gaps. The part behind such a first part is `dat+slice:/?offset=ADDRESS&length=N`, both decimal as everywhere, and the two are
opened together: a parser sees only these bytes, and they begin at 0 for it. A slice that isn't all in readable memory is an error that says where the gap is. The part can be left out if there
is only one readable region. A reference to another file is an error, since memory has no files beside it. A host that has no source for a scheme says so.

`dat` and `dev` parts have no name: their path is `/`. [disks.md](disks.md) says what the formats of disks give.

**The bytes of an object** are those of its `data` child if it has one (an archive's entry), else its span (a
tensor's elements). A part that reads bytes works on these.

**Reusing the tree.** A part first looks for a node that already holds the same bytes, opened with the same parser and
fixed state: under the object, then among the roots. Only without one it adds a root.

**The end.** A chain that ends at bytes nothing has opened (a file, a slice) opens them with the parser that
[identification.md](identification.md) gives. No parser, or several, is an error.

## Names

NAME is looked for in this order:

1. The children of the format's root whose value has a `name` that equals it, byte for byte.
2. The same in the lists beside them, which are loaded for it. So `ns+pytorch:/weight` is a tensor, and
   `ns+pytorch:/archive/data.pkl` is an entry of the archive it is stored in.
3. In a format whose objects have no names, keys and positions separated by `/`, as in a JSON pointer: `~1` is a `/` in a
   key, `~0` a `~`. The walk starts at the one part of the root that holds something (a document's root, a pickle's
   value; the messages of a model rather than the lists beside them) and goes through what was parsed from a value. A
   step into a list is a decimal position from 0; a step into an object is a text key, or else an integer key.
   When the root has no one such part but several values side by side (a BSON file of two documents, the objects of a
   Java stream), the first step is the position of one of them among the root's children, from 0, as in a list:
   `ns+bson:/1/name` is `name` in the second document. A child that is a leaf goes on in what was parsed from it, as
   everywhere in such a walk: `ns+lightgbm:/1/threshold` is the member `threshold` of the object under the second tree.

`id.KEY=VALUE` keeps the objects whose value has KEY equal to VALUE; numbers are written in decimal, booleans as
`true` and `false`. `id.occurrence` then picks one: a number from 1, or `last`, which is the default.
The last one is what unpacking an archive leaves behind.

A node whose value has `link` and `target` is another name of something else, as HDF5 has them. When NAME is such a node, or
begins with the name of one and a `/`, the walk goes on with the target and the rest of NAME:

- `hard`: the target is a name in the same tree.
- `soft`: the same; a target that does not begin with `/` starts at the group that the link is in.
- `external`: the target is a name in the companion that `file` gives (below).

A target that is only `/` is the format's root. A path goes through at most 32 links. `id.link=KIND` chooses the link
itself and does not follow it.

## References to other files

A manifest's `claims` names the fields of a node that hold a companion's file name (`shard` in a safetensors index).
When a part reaches such a node, the walk goes on in that file, next to the one the reference is in: it is opened with
the parser that identifies it, and the object with the same NAME is selected there. Both files can be entries of
one archive. `id.shard` accepts the name as the index has it, or the `file:` URL of the companion.

If the node's value has an `offset` too, only the object's bytes are in the companion (`location` in an ONNX model):
`length` bytes from `offset` on, or all from there without a `length`. The path stays at the node, and the file is read when
its bytes are asked for.

An object can also be in several pieces of other files (the external storage of an HDF5 dataset). Its node has no
bytes and no `offset` of its own, and children of one kind each name a companion with an `offset` (and a `length`). Its
bytes are those of the children, one after another in their order, as a source joined from them (`join`,
step-contract.md "Codecs"). Every child of that kind has to name one, or the node has no bytes. A piece whose file is
missing, or whose bytes reach past its end, is the error of the read, as for one piece.

Pieces can also be of other objects (a virtual dataset of HDF5). A child then has the bytes that its value names:

- `{[file,] object, at, length}`: `length` bytes of the object NAME `object`, in the companion that the claimed field names or, without one,
  in the same file. They begin at the element `at`: its place in the order of all elements if `at` is one number, else its place in each
  dimension of the object's `shape`; an element has `itemsize` bytes. Where the node with the pieces has `dtype`, `itemsize`,
  `byte_order` or `type`, the object has to have the same, because nothing is converted. The object can be in pieces too, up to 8 deep;
  one that is made of itself is an error.
- `{fill, length}`: the bytes `fill` over and over, a source made by `fill` (step-contract.md "Codecs").

If the pattern of the claim's member begins with `<stem>`, the field is only the end of the file name. It begins with what
the `*` of the claim's `anchor` stands for: with `"anchor": "*.index"` and `["data", "<stem>*"]`, the field `.data-00000-of-00001` in
`model.index` is `model.data-00000-of-00001`.

A reference must name something in its own directory or below it: an absolute name or a `..` is an error. A chain goes
through at most 8 references.

## Files in numbered parts

A claim with `parts` says that files with numbered names are one thing. `name` is how the names end: the first run of
`#` is the number of the part, from 1, and the second how many parts there are, each with exactly so many digits
(`-#####-of-#####.gguf`). `number` and `count` name objects in the file whose value has a `value` that says the same; the first part has
the number `first` there. A file is a part only if both agree. Otherwise it is a file of its own.

In a part, NAME is looked for in the file of the path first and then in the other parts, in order. They are opened as they are
needed, and nothing is added to the tree of a part. `id.part=N` looks only in part N; `ns+FORMAT:/?id.part=N` is the root of that part.
If NAME is found nowhere, the error says which parts could not be read.

## Names in a tree of files

A claim with `tree` says that the names in a file go on in others, as in a B+tree whose nodes are in files. `tree` is the kind of the nodes
that lead there. The children of a node of such a tree are sorted by `name`, byte for byte. NAME is under the last child whose name is
not after it. If that child is of the kind `tree`, the first `prefix` bytes of its name must be the first ones of NAME; they are taken off, and the
walk goes on with the rest in the `length` bytes from `offset` on of the file `file`, opened with the same parser. A child without `file` leads nowhere.

All files are named from the directory of the file that the path opened: `file` there, and the companions that nodes name. The first `base` bytes of `file` are
a directory that is added to it for what is further down. A walk goes through at most 64 files.

A file can hold several trees, such as the versions of a store. `id.KEY=VALUE` then chooses among the children of the kind `tree` of the first
file, and without it the last one is used: `ns+ocdbt:/params%2Fkernel?id.generation=3`.

`id.tree=I/J` without a NAME is the object that child I of the first file leads to, and then child J of that: this is how a program lists all names.

## Checks

`is.*` keys are checked on what their part gave, and a mismatch is an error:

- `is.size`: the number of bytes.
- `is.hash`: `ALGORITHM:LENGTH:OFFSET:HEX`, or `ALGORITHM:HEX`; several are separated by commas. LENGTH and OFFSET may
  be empty: the rest of the bytes, and 0. pparse computes `sha256` and `crc32`.
- `is.variant`: a word for the version or kind of the format. The node has it if the field `variant` of its value is that word, or if the word
  is `KEY-VALUE`, divided at its first `-`, and the value's field KEY is the text VALUE or the integer that VALUE writes in decimal
  (`protocol-4`). A field that is there and says something else is a mismatch; `variant` counts first. If neither field is there, or the
  part gave bytes and no node, the key is not checked.

Other `is.*` keys and algorithms are not checked; a host tells the user which. `hint.*` and `cred.*` are ignored. A hunt writes `hint.*` keys
into the paths of what it found: hunt-report.md says which.

## Identities

A path can be turned into a UUID, and so can the data and the node it leads to: [identity.md](identity.md).
