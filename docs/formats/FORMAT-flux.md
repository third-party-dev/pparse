# FORMAT: flux

Status: graph   Updated: 2026-12-16
Blocked: none (the BSON container is parsed by `lazy/bson`, see [FORMAT-bson.md](FORMAT-bson.md))
Producer(s): BSON.jl `@save`/`bson` (Julia); Flux.jl models saved with it (sample: Flux with Tracker-era types)        Extensions: .bson        Backlog: TASK-37

Resolution: "flux" in `ident/extensions.py:276-288` means Flux.jl, the Julia
ML library (ext `.bson`, maintainer FluxML). It is NOT the Black Forest Labs
FLUX diffusion model: those weights ship as `.safetensors` (or PyTorch zips)
and need no entry of their own (Netron's only other "FLUX" hit is a PyTorch
zip test file, `test/models.json:6177`). There is also no Flux-specific file
format: a "Flux model file" is a BSON.jl serialization of Julia objects
(`@save "m.bson" model`, as in the sample's producer script). The wire format
is plain BSON 1.1; Flux/Julia meaning lives in a tagged-document convention
layered on top (BSON.jl). `.bson` is also the MongoDB dump extension, so
identification must look at the tags, not the extension. Flux recommends saving `Flux.state` with either JLD2 or BSON.jl. The .bson convention analyzed here includes both whole-model structs and BSON state. The ident note "BSON/JSON or custom state/weights"
(`extensions.py:285`) is only half right: BSON yes, JSON not for this
extension.

Priority note: Phase A: status=identified schema=none netron=yes samples=public blockers=container:BSON family=none(BSON document tree with Julia type tags) effort=M

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| https://bsonspec.org/spec.html (accessed 2026-12-04, via fetch summary) | official | BSON 1.1: little-endian; document = int32 total size + elements + 0x00; element = type byte, cstring key, value; string = int32 len incl. NUL + UTF-8 + NUL; binary = int32 len + subtype + data; arrays are documents keyed "0","1",... ; type bytes 0x01 double, 0x02 string, 0x03 doc, 0x04 array, 0x05 binary, 0x08 bool, 0x0A null, 0x10 int32, 0x11 timestamp(uint64), 0x12 int64 | summary only, not verbatim |
| https://raw.githubusercontent.com/JuliaIO/BSON.jl/master/src/extensions.jl (downloaded 5.9 KB to scratchpad, accessed 2026-12-04) | official (reference writer/reader) | Julia lowering to tagged documents: `symbol` (l.7), `tuple` (l.10), `svec` (l.14), `ref` (l.19), `datatype` (l.66), `unionall` (l.82), `array` with `type`,`size`,`data` (l.97-99; bits types stored as raw bytes, 1-D non-bits arrays as a plain array l.96), `struct` with `type`,`data` (l.122-123), `jl_bottom_type` (l.198) | MIT |
| https://raw.githubusercontent.com/JuliaIO/BSON.jl/master/src/write.jl (downloaded, accessed 2026-12-04) | official | BSON element types the writer emits (l.1-9: null, bool, Int32, Int64, Float64, String, Vector{UInt8}, document, array; no Float32 element type); repeated mutable objects become `{tag:"backref", ref:<index>}` and root gets `_backrefs` array (l.76-79) | MIT |
| https://raw.githubusercontent.com/JuliaIO/BSON.jl/master/src/read.jl (downloaded, accessed 2026-12-04) | official | reader: binary subtype byte is read and ignored (l.~24-28) | MIT |
| https://raw.githubusercontent.com/JuliaIO/BSON.jl/master/src/BSON.jl (downloaded, accessed 2026-12-04) | official | `BSONType` enum (default numbering, matches spec), `BSON.parse` (README) = raw parse without Julia interpretation | MIT |
| https://raw.githubusercontent.com/JuliaIO/BSON.jl/master/README.md (accessed 2026-12-04, via fetch summary) | official | top-level object is a `Dict{Symbol,Any}`; `@save`/`@load`; loading is unsafe (arbitrary code execution) for untrusted files | no license text in README |
| https://raw.githubusercontent.com/JuliaIO/BSON.jl/master/LICENSE.md (accessed 2026-12-04, via fetch summary) | official | MIT "Expat" | |
| https://fluxml.ai/Flux.jl/stable/guide/saving/ (accessed 2026-12-04, via fetch summary) | official | Flux recommends `Flux.state` + JLD2 for long-term storage; BSON described only for "older `.bson` files" storing whole model structs | not stated as deprecated |
| Netron `source/flux.js` (local checkout dd82f5d, accessed 2026-12-04) | RE (third-party reader) | match on extension `.bson` only (l.12-13); reads BSON via `context.read('bson')` (l.21); resolves backrefs through `root._backrefs[ref-1n]` (1-based index, l.33-37); expects top-level `model` (l.48); then always throws "File contains unsupported Flux data." (l.52) | marked `// Experimental` (l.2); `flux-metadata.json` is an empty list; no model is built. Netron MIT |
| Netron `source/json.js:405-433,436-575` | RE | generic BSON reader: detection = first int32 (LE) equals file length (l.409-411); document header check size>=5 and last byte 0x00 (l.455-458); supports element types 0x01,0x02,0x03,0x04,0x05(subtype 0 only),0x08,0x0A,0x10,0x11,0x12 (l.484-553), rejects others; array index must be sequential (l.554-557); trailing bytes after root are an error (l.574) | `view.js:7071` also uses it for `bson` content type; registered at `view.js:7320` for `.bson` |
| Netron `test/models.json:2189-2196` | RE | one `flux` test entry `helloworld.bson` from netron issue 334, expected error "File contains unsupported Flux data." | |

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| BSON 1.1 wire format (spec) | BSON.jl (current master read) | n/a. Julia-level tags are version-tolerant by design ("backwards compatible" claim in README, unconfirmed on bytes) | helloworld.bson |
| Julia type layouts inside `struct`/`datatype` | Flux/NNlib/Tracker types vary by Flux version (sample is Tracker-era: `Tracker.TrackedArray`, `Tracker.Tracked`, `Flux.Dense`, `Flux.Chain` seen in its strings) | modern Flux (Zygote, no Tracker) stores plain `Array` fields; exact differences not researched | none |

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| helloworld.bson | 3b00114c8bfa4585acab1310c6f09770dd449d68d4a71b2931341fe046b0104b | 7873 B | Flux Tracker-era `Chain(Dense(10,5,relu),Dense(5,2),softmax)` | https://github.com/lutzroeder/netron/files/3638212/helloworld.zip (zip 2986 B, also holds helloworld.jl and helloworld.json 19901 B; netron issue 334) | unstated (user attachment) | `using Flux; using BSON: @save; model = Chain(Dense(10,5,relu),Dense(5,2),softmax); @save "helloworld.bson" model` (contents of helloworld.jl) |

Downloaded to scratchpad only (`.../scratchpad/flux-sample/`), not in PKG tests. Modern fixtures are in `tests/data/flux`. The separate Julia producer uses the pinned versions below.

## Schema and family
- Schema: none (no Flux-specific schema). BSON itself is specified in prose (bsonspec.org); the Julia tag convention is defined only by BSON.jl source (MIT). Shippable: nothing to ship; a pparse reader would be hand-written from the spec.
- Netron reader: yes (`source/flux.js`, experimental, identifies only; generic BSON in `source/json.js`).
- Family (§4 catalog): no row fits. Closest in spirit: `lazy/pickle` (a typed object graph whose arrays are the tensors; must never be executed, only walked) and `lazy/json` (tree of named values). The BSON layer is provided by the existing BSON parser.

## Identification
- Magic / signature: none. Structural: `int32 LE at 0 == file size`, last byte 0x00, byte at 4 is an element type (E3, sample: `c1 1e 00 00` = 7873 = file size, final byte 0x00).
- Cheap structural checks (<=4 KiB head, optional tail): size at 0 equals file length; element walk from offset 4 using the type/cstring/value rules stays inside the document; top-level key `model` (or other `@save` variable names) whose value is a document with `tag` = "struct" (sample bytes at 0x04: `03 'model' 00`, then `02 'tag' 00 .. 'struct'`). `_backrefs` array near the tail when shared objects exist (sample tail shows it). Only the top-level document size equalling file length is guaranteed; the first bytes of the sample match what BSON.jl documents.
- Distinguish from: MongoDB `mongodump` `.bson` files (a concatenation of documents, so int32 at 0 is the first document's size, not the file size; Netron's detector would reject them); UBJSON (starts `{`/`[`); JLD2 (HDF5 signature). Flux vs a generic BSON file: presence of Julia tags (`tag` in struct/datatype/array/backref/tuple/symbol) and `Flux`/`NNlib` names in `datatype.name` arrays.
- Probe design: Rank.STRUCTURE for "valid BSON document tiling the whole file"; Rank.MAGIC-equivalent only after finding Julia tags and a `Flux` name; extension `.bson` is a weak signal. Beware: matching requires a full size check, and scanning for `Flux` strings needs a bounded document walk, not a substring search.

## File map
The legacy sample is one BSON document:
| Offset | Length | Name | Type/Encoding | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| 0 | 4 | document size | int32 LE = 7873 = file size | E3 | no |
| 4 | .. | elements (first: `model`, type 0x03) | BSON elements | E3 | no |
| 7872 | 1 | document terminator 0x00 | byte | E3 | no |
The generic BSON view accounts for all elements and byte extents.

## Structures
Per the sources (unconfirmed on bytes except where stated):
- BSON document/element layout: see Sources (spec, Netron `json.js`).
- `struct` document: `tag`="struct", `type` (a datatype document or a backref to one), `data` (array of field values; primitive-type structs store raw bytes) (`extensions.jl:122-123,112-120`).
- `datatype` document: `tag`="datatype", `name` (array of strings, a module path, e.g. Flux, Chain), `params` (array of types/values) (`extensions.jl:66-68`). Seen in sample strings.
- `array` document: `tag`="array", `type`, `size` (array of int64 per sample tail bytes: `12 '0' 00 02 00 00 00 00 00 00 00`), `data` (binary subtype 0x00, raw little-endian bytes of the column-major array) (`extensions.jl:97-99`; sample tail shows `05 'data' 00 08 00 00 00 00` = binary, length 8, subtype 0).
- Backrefs: `{tag:"backref", ref:<int64>}` into root `_backrefs` array, 1-based per Netron (`flux.js:37`); `_backrefs` also lives in the document (`write.jl:76-79`). Cycles are possible (README says circular data structures are supported), so a resolver needs cycle protection.

## Tensors
- Where metadata lives: `array` documents (element type via the `type` datatype, shape via `size`), usually inside `struct` fields of Flux layers (`Dense` weight/bias, etc.). Layer names are Julia type names in `datatype.name`.
- Where data lives: the `data` binary element of the same document, in this file; offset = position of the binary value; length = its int32 count; no alignment (BSON gives none). A generated non-square matrix confirms column-major data in Julia dimension order.
- dtype: derived from the element type datatype name (Core Float32 in the sample, `sizeof(type)` bytes per element, `extensions.jl:102-106`); map to registry names (F32 for Float32, plus F64, F16, I8... for corresponding Julia types, `Int` = I64). Unconfirmed: which wrapper types (Tracker.TrackedArray, `Array` params) hold the data in each Flux version.
- Packed/quantized: none known.

## Graph
There is no serialized graph IR. A Flux model is a Julia struct tree (`Chain` holding a tuple of layers, `Dense` with weight/bias/activation function as `struct` of a function type such as `NNlib.relu`; sample strings show these). Layers are applied in tuple order for `Chain`; richer topologies (`Parallel`, `SkipConnection`, custom structs) are just structs. The view derives the ordered links for Chain from its stored tuple and keeps nested Chains as subgraphs.

## Provenance metadata
The tested BSON documents do not store Julia, BSON.jl or Flux version numbers. The view exposes stored variable names and the size of the backref table.

## Companion files and dependencies
- Uses the existing BSON parser in `lazy/bson`.
- No companion files. Custom layer types reference Julia modules by name only (`Main`, `Flux`, `NNlib`); no code is stored except possibly anonymous functions (BSON.jl `anonymous.jl`, not read). Never evaluate.
- JLD2 (Flux's current default) is HDF5-based and would depend on TASK-18.1 (not part of ident's `flux` entry).

## Schemas
None.

## Inferences
| Claim | Evidence | Counter-evidence checked |
| --- | --- | --- |
| helloworld.bson is a single BSON document: int32 at 0 (7873) equals the file size and the last byte is 0x00 | E3 (size redundancy, terminator), checked on first and last 4 KiB (file is 7873 B, so windows overlap) | MongoDB multi-document dumps would fail the size test |
| Its first element is key `model` of document type with `tag`="struct" and a `type` datatype document | E3 (matches BSON.jl `struct` lowering, `extensions.jl:122-123`; bytes `03 model 00 .. 02 tag 00 07 00 00 00 struct 00 03 type 00`) | none |
| Backrefs and a root `_backrefs` array are present | E3 (head shows `tag`/`backref`/`ref` documents; tail shows `_backrefs` key) | |
| Float32 `array` documents store raw bytes in a binary element with subtype 0 | E1/E3 on the one tail fragment (`05 data 00`, length 8, subtype 0, zero bytes; `size` int64 elements) | only one fragment seen; full walk not done |
| No Flux-specific magic exists | E3 absence in head and tail of the sample | n/a |

## Byte confirmation and test vectors

Julia 1.10.10 and BSON.jl 0.3.9 parsed the legacy sample statically with
`BSON.parse`. Its single BSON document tiles all 7873 bytes (E4). The
Flux Chain wraps a tuple of two Dense structs and an NNlib softmax
reference. Both Dense structs contain Tracker.TrackedArray fields.
Physical BSON binary offsets for the direct value fields are:

| Role | Offset | Length | Julia shape |
| --- | ---: | ---: | --- |
| Dense 0 weight | 1275 | 200 | [5,10] |
| Dense 0 bias | 2313 | 20 | [5] |
| Dense 1 weight | 3372 | 40 | [2,5] |
| Dense 1 bias | 4250 | 8 | [2] |

The _backrefs table occupies the end of the document and has four more
physical array buffers at 5807, 6565, 7330, 7862. The table buffers and
the corresponding direct value buffers have different byte hashes in
the two weight cases. Preserve their locations independently and
resolve a reference only by its one-based index (E4/E5). Tracker's
additional buffers are not inferred to be Dense weights. Float32 bytes
and dimensions agree with source and with BSON.parse. Julia array
elements are column-major.

The legacy tracker source confirms fields `tracker, data, grad` in
[`TrackedArray`](https://github.com/FluxML/Tracker.jl/blob/v0.2.6/src/lib/array.jl)
and `ref, f, isleaf, grad` in
[`Tracked`](https://github.com/FluxML/Tracker.jl/blob/v0.2.6/src/Tracker.jl)
(MIT, accessed 2026-12-16). The four direct values are the model parameters,
and each gradient has two logical paths to the backref table. The 16 bytes
of scalar Tracker identifiers remain opaque to the Flux view. BSON coverage
is 7873/7873 and Flux layout coverage excluding those regions is 7857/7873.

Modern CPU fixtures were generated with Julia 1.10.10, Flux 0.16.5 and
BSON.jl 0.3.9 (`tests/labs/flux/generate.jl`).

| File | Bytes | SHA-256 | Evidence |
| --- | ---: | --- | --- |
| modern.bson | 3288 | a78070aa468f148518f45116fed6ebe81e46b955a744088eb325bb8624449978 | Dense arrays at 1183, 1343, 1892, 2036 (E5); two Dense nodes and softmax |
| state.bson | 4077 | a74f2bbd2d17b25a17668f0a00185a2fb2d2c0504ffbf45bef45176ddf0ea426 | NamedTuple field names via symbol tuple in datatype parameters; no graph (E5) |
| aliases.bson | 2904 | 0566907d6519b7e97770968051bc9f5bc514176fcfb06c368461b33cade946c9 | refs 7 and 8 share buffers at 2733 and 2893 across two Dense layers (E5) |
| bits.bson | 518 | 2c180178f4bf896143dc9766570b7ac7fa5f7e6780742277c983f9b22205550b | Complex with Float32 type parameter, Bool vector and rank-zero I16 (E5) |

Each modern fixture tiles fully (100%). A state-only document without a
Flux datatype receives generic BSON identification, since NamedTuple is
a Julia value shared by applications. The explicit Flux view reads its
BSON.jl fields and arrays.

The [Flux save guide](https://fluxml.ai/Flux.jl/stable/guide/saving/)
(accessed 2026-12-16) covers BSON whole structs and Flux.state.
The [Flux 0.16.5 field declarations](https://github.com/FluxML/Flux.jl/blob/v0.16.5/src/layers/basic.jl)
(MIT, accessed 2026-12-16) define Chain.layers and the Dense weights,
bias and activation positions.

## Open questions / next session

- BatchNorm, Conv and higher-level combinators may contain additional
  named fields. Preserve their typed object tree and avoid assuming how
  custom layers are wired or calling Julia functions.
- Julia's bits payloads use host byte order. The tested fixtures are
  little-endian, and no independent byte-order flag is present.
