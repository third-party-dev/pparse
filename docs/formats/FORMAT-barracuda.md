# FORMAT: barracuda

Resolution: "barracuda" = the Unity Barracuda neural-network model file, extension `.nn`
(Barracuda is the Unity inference package, superseded by Sentis / "Inference Engine").
It is a plain little-endian binary file (NOT JSON, NOT FlatBuffers, NOT protobuf).
Note: the `notes` in `ident/extensions.py` (lines 47-51) say "Uses custom JSON model
serialization"; that is contradicted by the sources and by the fingerprint check below.
(The same list also has a missing comma after `Keras`, which concatenates two strings.)
Not to be confused with Sentis `.sentis` files (FlatBuffers), see Identification.

Status: graph   Updated: 2026-12-22
(identified = header fields of one public sample parse consistently; nothing beyond the first 4 KiB and last 4 KiB was read)
Blocked: none
Producer(s): Barracuda editor `NNModelImporter`/`ONNXModelImporter` via `ModelWriter` (Barracuda 0.2.x-3.0.x); ML-Agents `barracuda.py` converter (writes v16)        Extensions: .nn        Backlog: TASK-21

Priority note: Phase A: status=identified schema=none netron=yes samples=public blockers=none family=magic+header (int64 version, no ASCII magic) + inline layer/tensor-info table + raw weights (copy lazy/gguf) effort=S

## Sources
Access date for all web sources: 2026-12-04.

| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| Netron `source/barracuda.js` (local checkout, commit dd82f5d) | RE / third-party reader (MIT, Lutz Roeder), marked "Experimental" at line 2 | Full read path: `match` (lines 8-18), `NNModel` constructor (lines 195-256, comment cites Model.cs 1.3.2), op-type table (lines 351-428), activation table (line 258), float32-only dtype (lines 171-175) | Netron has a reader, no schema. Does NOT handle weights-type (v>=20) nor weights alignment (v>=19): it seeks to `position + offset*itemsize` straight after the layer table (lines 248-253). Only float32. |
| https://raw.githubusercontent.com/Unity-Technologies/barracuda-release/release/3.0.1/Barracuda/Runtime/Core/ModelWriter.cs | Official source (Unity Companion License, see below) | Exact serialization order (`Save`) | Fetched through a summarising fetch tool, so field order is secondhand; treat byte widths marked "unconfirmed" until checked against the raw file. |
| https://raw.githubusercontent.com/Unity-Technologies/barracuda-release/release/3.0.1/Barracuda/Runtime/Core/ModelLoader.cs | Official source | Exact deserialization order (`LoadAsync`), version checks, 8D axis patch, weights type, alignment, trailer | Same caveat. Most authoritative description of version-dependent behaviour. |
| https://raw.githubusercontent.com/Unity-Technologies/barracuda-release/release/3.0.1/Barracuda/Runtime/Core/Model.cs | Official source | Constants: `Version = 20`, `LastVersionWithout8DSupport = 16`, `LastVersionWithoutWeightsAlignmentSupport = 18`, `WeightsAlignment = 16`; `Metadata` dictionary; `IrSource/IrVersion/ProducerName` | |
| https://raw.githubusercontent.com/Unity-Technologies/barracuda-release/release/1.3.2/Barracuda/Runtime/Core/Model.cs | Official source (older) | `Version = 17`; Layer.Type / Layer.Activation enums (no NonZero/Where/ArgMax/ArgMin/ConstantOfShape in Netron's table, those appear in later releases) | Netron's reader targets this release. |
| https://raw.githubusercontent.com/Unity-Technologies/barracuda-release/release/3.0.1/Barracuda/Runtime/Core/BarracudaArray.cs | Official source | `DataType`: Float=0 (4 B), Half=1 (2 B) | |
| https://raw.githubusercontent.com/Unity-Technologies/ml-agents/release_2/ml-agents/mlagents/trainers/barracuda.py | Official source (ML-Agents, Apache-2.0) | Python writer: `<q` int64 version (16), `<i`, `<f`, ASCII strings, offsets/length in 4-byte units, no padding | Only writer outside Unity; also documents that its default output extension is `.bc`, not `.nn` |
| https://raw.githubusercontent.com/Unity-Technologies/barracuda-release/release/3.0.1/CHANGELOG.md | Official | 2.4.0 (2021-12-14) half-precision weights on disk; 2.1.0 ONNX `metadata_props` -> `Model.Metadata`; 0.2.0 introduced `.nn` extension and `NNModelImporter` | |
| https://github.com/Unity-Technologies/barracuda-release | Official repo, default branch `release/3.0.1` | README says Barracuda "has been replaced by the Sentis package" | `Barracuda/Runtime/Core/{Model,ModelLoader,ModelWriter,BarracudaArray}.cs`, `Barracuda/Editor/NNModelImporter.cs` |
| https://docs.unity3d.com/Packages/com.unity.barracuda@1.0/manual/index.html | Official docs | Import pipeline built on ONNX; PyTorch/TF/Keras reach Barracuda via ONNX | No file layout; no mention of `.nn` on this page |
| https://docs.unity3d.com/Packages/com.unity.sentis@1.4/manual/serialize-a-model | Official docs | `.sentis` = FlatBuffers, `Sentis/Runtime/Core/Serialization/program.fbs`; description then weight chunks | Different format; Sentis source not examined |

Licenses: barracuda-release is under the Unity Companion License (LICENSE.md, copyright 2021 Unity Technologies ApS); only facts recorded here, no code copied. ML-Agents: Apache-2.0. Netron: MIT.

## Versions
Version = first int64 of the file (little-endian; loader uses `value % 0xff`, see Open questions).

| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| 16 | ML-Agents `barracuda.py` (release_2); Barracuda <= ~1.x | Axis values for Reduce*/Gather/Concat layers are 4D-relative and patched to 8D on load (ModelLoader). No weights type, no alignment padding, no metadata. | public 3DBall.nn (below) |
| 17 | Barracuda 1.3.2 (`Model.Version = 17`) | 8D shape support (`LastVersionWithout8DSupport = 16`) | none |
| 18 | `LastVersionWithoutWeightsAlignmentSupport = 18` | not detailed in sources read | none |
| 19 | (loader condition `version >= 19`) | weights block preceded by alignment padding to 16 B | none |
| 20 | Barracuda 3.0.x (`Model.Version = 20`) | adds int32 weights data type (Float=0, Half=1) before the padding; one type for the whole model | none |

Also from ModelLoader (3.0.1): metadata key/value pairs are read when `version >= 18`; the trailer (IrSource etc.) is optional (EndOfStream ignored). Accepted version set in the 3.0.1 loader is exactly {Model.Version=20, 16, 18} (unconfirmed reading of the summary; 17/19 may still occur in files produced by other releases).

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| 3DBall.nn | 40f7a4ce87eb311f905b498f4f1fd78d049d8d397cbe3a70271fa1f0fd25ce0f | 77954 | 16 | https://raw.githubusercontent.com/Unity-Technologies/ml-agents/release_2/Project/Assets/ML-Agents/Examples/3DBall/TFModels/3DBall.nn | Apache-2.0 (ML-Agents repo) | ML-Agents TF -> Barracuda converter (barracuda.py) |

Not in PKG; downloaded for the fingerprint check into the Phase A scratchpad only (path `/tmp/claude-1000/s/807194241304/scratchpad/barracuda-sample/3DBall.nn`), nothing uploaded.
Other public samples (names and sizes from the GitHub contents API; not downloaded): ML-Agents `release_2` `3DBallHard.nn` (97194 B); `release_8` `3DBall.nn` (78149 B), `3DBallHard.nn` (97389 B), `Visual3DBall.nn` (1483938 B). ML-Agents `release_21` ships `.onnx` instead. No local `.nn` sample in PKG tests (searched `tests/` by name; `/usr/share/aptitude/aptitude-defaults.nn` is an unrelated file).
Small samples for newer versions (19/20, Half weights): generate with a Unity editor import of an ONNX model (needs Unity + Barracuda 3.0.x; toolchain, not available here) or look for `.nn` files in later ML-Agents releases (unchecked).

## Schema and family
- Schema: none. No `.proto`/`.fbs`; the layout is hand-coded C# (`ModelWriter.Save` / `ModelLoader.LoadAsync`). Nothing to ship; the layout is recorded in this doc.
- Netron reader: yes (`source/barracuda.js`; no bundled schema).
- Family (SKILL §4 catalog): closest row is "Magic + KV metadata + tensor-info table + aligned data" (`lazy/gguf`), except there is no ASCII magic (version int64 at offset 0) and the tensor-info table is nested per layer. The layer table is an inline graph description, so also similar to the om "ModelDef" idea. Parser to copy: `lazy/gguf` for tensor offset+length from a table then on-demand data; no container needed.

## Identification
- Magic / signature: none. Offset 0 = int64 LE version. Netron `match` (barracuda.js:8-18): stream longer than 12 bytes, `byte[0] <= 0x20` and `byte[1..7] == 0` (weak, any small int64). Sample: `10 00 00 00 00 00 00 00` (E4 for the sample; the rule itself E1).
- Cheap structural checks (<=4 KiB head), all following the load order: after int64 version, `int32 n_inputs`, each `(string, shape)`; `int32 n_outputs` + strings; `int32 n_memories`; `int32 n_layers`; strings are `int32 length` + ASCII chars; shapes are `int32 rank` + `rank x int32`. Lengths must stay inside the file; `n_layers` plausible; first layer in ML-Agents-converted files is `type=255` ("Load") holding constant tensors. Tail: raw float32 data (v16: no trailer; v>=18 tail should end with IrSource/IrVersion/ProducerName strings and metadata map, unconfirmed).
- Distinguish from: Sentis `.sentis` (FlatBuffers: u32 root offset at 0, not an int64 small-int; schema `program.fbs`); a tiny little-endian int64 at offset 0 is also what many unrelated binaries start with, so extension `.nn` is needed. Sega "NN" chunk files share the extension (`.nn` search noise, unrelated). ML-Agents' own converter default extension is `.bc` (barracuda.py), same layout.
- Probe design: Rank.STRUCTURE (no magic), weak signals: extension `.nn`, version in {16..20} with bytes 1..7 zero, `n_inputs`/`n_layers` small and string lengths within bounds, layer count x minimum record size <= file size.

## File map
Layout as stated by ModelLoader / ModelWriter (3.0.1) and Netron; marked unconfirmed except where the sample check proved the head (E3/E4). Offsets relative to file start; the weights block position is computed, not stored.

| Offset | Length | Name | Type/Encoding | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| 0 | 8 | version | int64 LE | E4 (sample v16) | no |
| 8 | variable | inputs | `int32 n`, n x (string name, shape) | E4 head of sample | no |
| . | variable | outputs | `int32 n`, n x string | E4 head of sample | no |
| . | variable | memories | `int32 n`, n x (shape, string in, string out) | unconfirmed (n=0 in sample) | no |
| . | variable | layers | `int32 n`, n x layer record (below) | E3 for the first 17 layers of the sample (tensor offsets tile) | no |
| . | 4 | weights type | int32 (Float=0, Half=1), only if version >= 20 | unconfirmed | no |
| . | 1..16 | alignment padding | zero bytes, only if version >= 19; `16 - (pos % 16)`, a full 16 bytes if already aligned | unconfirmed | no |
| . | sum(length) x itemsize | weights | raw elements, all layers/tensors concatenated in layer order | E3 (offsets tile in head); tail 4 KiB of sample is float32 values | no |
| . | variable | trailer (v>=18 or optional) | strings IrSource, IrVersion, ProducerName; `int32 n_warnings` x (layer, message); `int32 n_meta` x (key, value) if version >= 18 | unconfirmed; absent in sample v16 | no |

Whole-file accounting for a sample (coverage) not done; Phase B must tile the file end to end (start of weights = end of layer table (+ type int32 + padding for newer versions); end of weights = start of trailer).

## Structures
Layer record (unconfirmed except sample head; same order in ModelLoader, ModelWriter, barracuda.py and Netron):

| Order | Width | Name | Notes | Evidence |
| --- | --- | --- | --- | --- |
| 1 | string | name | | E3 (sample) |
| 2 | int32 | type | Layer.Type enum (table in Netron barracuda.js:351-428; full list in Model.cs); 255 = Load (constants only, no inputs) | E3 |
| 3 | int32 | activation | Layer.Activation enum (Netron barracuda.js:258); used when type == 50 (Activation) or as fused activation | E3 |
| 4-5 | int32 x2 | dummy | written as 0 | E1 |
| 6 | int32-array | pads | `int32 n` + n x int32; sample has n=4 zeros | E3 |
| 7 | int32-array | strides | | E3 |
| 8 | int32-array | pool size | | E3 |
| 9 | int32 | axis | -1 default in sample; patched to 8D for some layer types when version <= 16 | E3 |
| 10-11 | float32 x2 | alpha, beta | | E3 |
| 12 | int32 | dummy | | E1 |
| 13 | string-array | inputs | names of producing layers or constants (edges by name) | E3 |
| 14 | int32 | n_tensors | | E3 |
| 15.. | per tensor | name string, shape (`int32 rank` + dims), `int64 offset`, `int32 itemsize`, `int32 length` | offset and length are in ELEMENTS (not bytes); byte position = weights_start + offset*itemsize, byte length = length*itemsize (Netron lines 248-253; barracuda.py states 4-byte units). Sample: offsets tile contiguously (0,1,2,...,38,1062,1190,...) | E3 |

Strings: `int32 char count` + chars, ASCII in ML-Agents; ModelWriter writes `str.Length` chars with the stream encoding (non-ASCII ambiguity, unconfirmed). Count fields are untrusted; use bounds checks.

## Tensors
- Metadata: inside each layer record's tensor sub-table (name, shape as rank-prefixed int32 array, offset, itemsize, length). Constants of the model are usually carried by `type=255` ("Load") layers with no inputs, which Netron turns into initializers (barracuda.js:50-58); other layers (Dense, Conv2D, ...) carry their kernel/bias directly.
- Data: single contiguous block after the layer table (after the weights-type int32 and alignment padding in v>=19/20); no per-tensor headers; whole-model shared array in the Unity loader.
- Offset base: weights start; unit = elements; byte offset = offset*itemsize (unconfirmed for Half, where the loader uses the model-wide `DataItemSize`; the per-tensor `itemsize` field is the on-disk hint Netron uses).
- dtype mapping (decision-2): Float(0)/itemsize 4 -> F32; Half(1)/itemsize 2 -> F16 (v>=20, CHANGELOG 2.4.0). No integer or quantized types in the sources read. Netron supports itemsize 4 only.
- Shapes: rank-prefixed int32 arrays; rank 4 in v<=16 (NHWC-like `[N,H,W,C]` with -1 for unknown batch in inputs, sample `[-1,1,1,8]`); up to rank 8 from v17. Dimension order/semantics unconfirmed.
- Quantization: not described in sources read (CHANGELOG has no mention).

## Graph
- Layers are in topological order with edges by NAME: each layer's `inputs` string array refers to another layer's name or a constant tensor name (model inputs: `vector_observation`); a layer's single output has the layer's name (Netron barracuda.js:128-130).
- Op type id -> name: Layer.Type enum (Model.cs 1.3.2 and 3.0.1; Netron table with categories). Fused activation in the `activation` field (type 50 = standalone Activation layer; Netron barracuda.js:131-137).
- Attributes: pads, strides, pool size, axis, alpha, beta (fixed record fields), no generic attribute map.
- Graph I/O: `inputs` (name + shape) and `outputs` (names). `memories` (shape, in name, out name) model recurrent state feedback (LSTM). Subgraphs/control flow: none (flat DAG); recurrence only via memories.
- Sample check: layer 4 is `type=50, activation=111 (Sqrt)`, layer 8 `type=1 (Dense)` with kernel `[8,1,1,128]` and bias `[1,1,1,128]` tensors attached.

## Provenance metadata
- Trailer strings IrSource, IrVersion, ProducerName (defaults "Script"/"NA"/"Script" in Model.cs), importer warnings list, and (v>=18) a string-to-string `Metadata` map (ONNX `metadata_props`, CHANGELOG 2.1.0). Absent in the v16 sample.
- ML-Agents models keep metadata as float constants in the first `Load` layer: `action_output_shape`, `memory_size`, `version_number`, `is_continuous_control` (sample, E3).

## Companion files and dependencies
None. `.nn` is self-contained. `.meta` Unity sidecars exist in the repos but are not part of the format. No container parser needed (no pparse-cont task).

## Schemas
None (no schema files to ship).

## Inferences
- Sample 3DBall.nn (public, 77954 B, sha256 above), first 4 KiB parsed with a throwaway script (scratchpad `/tmp/claude-1000/s/807194241304/scratchpad/bc_head.py`, not in PKG): version int64 = 16; 1 input `vector_observation [-1,1,1,8]`; outputs `action`, `action_probs`; 0 memories; 34 layers; layer 0 is `type=255` "Load" holding the first constant tensors (offsets 0..37 are consecutive 1-element constants, count not determined); tensor offsets of the first 17 layers are strictly contiguous (each offset == previous offset + previous length; reaches 17960 elements), supporting the elements-unit rule. Evidence E3 for the layer-record field order and offset/length tiling (self-describing, tiles with no gaps), E4 for header counts. Counter-evidence checked: none contradicts Netron's reader. Last 4 KiB: raw float32 values only, no readable trailer strings, consistent with v16 having no trailer. Not verified: total of weight lengths vs file size (needs full layer table walk, Phase B).
- Negative finding: `ident/extensions.py` note "custom JSON model serialization" is wrong for `.nn` files (file begins with binary int64, not `{`).

## Open questions / next session
- Why the loader does `version = value % 0xff`: ML-Agents barracuda.py has a commented-out `VERSION = 0xBA22AC0DA000 + BARRACUDA_VERSION`, so files may exist whose int64 carries a high-bit tag; Netron's match would miss them. Look at samples from other releases.
- Which version numbers actually shipped in files (17, 19?) and the exact loader accept set; confirm `Model.Version` history per release (only 16, 17 and 20 known).
- Confirm on raw files: weights type int32 position (v>=20), padding formula (full 16 B when aligned), trailer layout and the `>= 18` metadata map, string encoding for non-ASCII, Half weights (itemsize field value and element unit).
- Walk the whole 3DBall.nn layer table: does `sum(length)*4` plus header end exactly at EOF (coverage = 100%)?
- Layer types beyond Netron's table (NonZero 70, Where 149, ArgMax 163, ArgMin 164, ConstantOfShape 199 appear in 3.0.1 Model.cs summary) and numeric semantics of axis (Convert4DTo8DAxis).
- Source access was through a summarising fetch tool; re-read raw ModelWriter.cs/ModelLoader.cs line by line in Phase B to confirm widths (`axis`, `alpha`, `beta` types only inferred from Netron/barracuda.py).
- Sentis `.sentis` (FlatBuffers `program.fbs`) is a separate future task if wanted.

## Test vectors
- 3DBall.nn (v16): version 16, 1 input, 2 outputs, 0 memories, 34 layers, layer 0 = Load with constants; first-17-layers tensor tiling reaches 17960 elements; first tensors: kernel `[8,1,1,128]` offset 38 length 1024, bias offset 1062 length 128. Expected tensor count and coverage % not yet determined (needs full parse).

## Implementation (2026-12-22)

Code: `lazy/barracuda`, `view/barracuda.py`; CLI `pparse barracuda view`. Samples: the public ML-Agents `3DBall.nn`
(v16, Apache-2.0, `tests/data/barracuda/`) and a writer that follows `ModelWriter.Save` (versions 16-20, F16 and F32).

- E4 (v16 sample): header, 34 layers and the weights tile the file exactly (100 % coverage).
- Source only, exercised with the synthetic writer (no real v18-v20 sample): weights-type int32, 16-byte padding
  (a full 16 when already aligned), trailer and metadata map. Layout read from the raw 3.0.1 `ModelWriter.cs` / `ModelLoader.cs`.
- String lengths count UTF-16 units; bytes are UTF-8.
- Op and activation names come from the 3.0.1 `Model.cs` enums.

Open: confirm v19/v20 on a Unity-produced file; the high-bit version tag (`raw_version` is kept when `value % 0xff` differs).
