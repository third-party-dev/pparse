# FORMAT: circle

Status: complete (layout; HUFFMAN, GGML and sparse payloads stay opaque)  
Updated: 2026-12-22  
Blocked: none for schema-driven parsing  
Producers: Samsung ONE (`tflite2circle`, `onnx2circle`, `circle_plus_gen`), TICO  
Extension: `.circle` · Beads: `yannt-w9g` · Backlog: TASK-27

Circle is Samsung ONE's TensorFlow Lite-derived model format. The root
FlatBuffer contains indexed graphs, tensors, metadata and buffer descriptors.
Some descriptors point to data beyond the FlatBuffer, within the same file.

## Sources

| Source (accessed 2026-12-17) | Kind | Coverage and license |
| --- | --- | --- |
| [Samsung ONE archived schemas][schemas], [0.10][schema] | Official | FlatBuffers namespace `circle`, root `Model`, revision history, all field types and enums. Schema header is Apache-2.0. 0.10 SHA-256 `d995cda80695e3cf01f85cebc79b5077a39af569941380e00df52298b6a09d18`. |
| [ONE 1.30.0 converter][writer], [Circle opcode reader][op-reader], [luci constant exporter][constants] | Official | External buffer placement, signed legacy opcode selection, packed four-bit and string encodings. Apache-2.0 source. |
| [Circle MLIR importer][importer], [training schema][train-schema], [training metadata producer][train-tool] | Official | File-relative external payloads, nested training metadata and its producer. Schema and code headers are Apache-2.0. |
| [ONE runtime Circle loader][loader], [bundled GGML layout][ggml] | Official | Circle CPU loader binds Q4_0 and Q8_0. GGML defines its block layouts and carries an MIT license. |
| [Netron Circle reader][netron] and matching generated schema | Third-party reader | CIR0 detection, binary and JSON reads, optional appended ZIP, graphs and tensors. MIT. See opcode caveat below. |

## Versions

`Model.version` is a little-endian u32, default 0 when the vtable slot is
absent. The minor schema revision is omitted from the file (E5). All four
public samples and the ONE 1.30.0 writer output have an omitted version slot,
and decode to 0. A common ADD model compiled with FlatBuffers 23.5.26 against
each archived schema from 0.3 through 0.10 produced eight byte-identical
416-byte files. All decoded with 0.10. Neither the identifier nor the features
in that ADD file distinguish those revisions.

| Schema history | Changes noted by the schema | Byte checks |
| --- | --- | --- |
| 0.0–0.2 | TFLite 1.13.1 baseline, then TF 2.2-rc2 changes and Circle BCQ ops | History only. No archived schema or writer sample was checked for these revisions. |
| 0.3–0.6 | Shuffled FC weights, then TFLite 2.7, 2.10.1 and 2.13 bases | Common ADD control for each revision. |
| 0.7–0.8 | TFLite 2.15 base, deprecated subgraph data format, then GRU and UINT4 | Common ADD controls. ONE 1.30.0 converter built against the archived Circle 0.8 schema for the external-buffer control. |
| 0.9 | GGML and MX tensor types, MX quantization, RoPE and a tensor compression field | Common ADD and 0.10 feature control carrying the retained 0.9 fields. |
| 0.10 | TFLite 2.20 base, RUN_MODEL and ATTENTION | Common ADD and modern feature controls. |

## Samples

Public binaries were read locally from the pinned ONE repository. Their
repository provenance is recorded below. Individual redistribution terms
were not established, so the binaries were kept out of this repository.

| File | Bytes | SHA-256 | Source and producer |
| --- | ---: | --- | --- |
| `one-conv2d.circle` | 556 | `e6282093842490b9d50bd124e4b472781efe984870cbe6ce7c3b23e6d12d9166` | [ONE runtime test][conv]; description `ONE-tflite2circle`. |
| `one-explorer.circle` | 672 | `c9a9e0c3c2345633452f2f0314790ad7a3a60c35f6c6b4844bb344d842367634` | [ONE model explorer test][explorer]; same description. |
| `one-training-sample.circle` | 1368 | `0969afc2879d7858ff9db4e9fdaea301ad569da09f547efdcacf516ed327c3e4` | [ONE training example][training]; same description. |
| `one-training-tparam.circle` | 1528 | `8f839e8b49b5a8cfdfe1770ce2fd3bf026f02e905f755a0c862a99ee5ef7b75f` | [ONE training example with metadata][tparam]; same description plus a `CIRCLE_TRAINING` record. |
| `basic-0.3.circle` through `basic-0.10.circle` | 416 each | `1059769c337e4050434473520a8fb24921f847c53b986e11eb8be6e3253e74f6` | `flatc -b` with each archived schema and the same ADD JSON. |
| `one-external.circle` | 496 | `28e804359a20c6e97fef0262d8e96d5999bdbee59fd7916cd8c45c28e1fbf8b6` | ONE 1.30.0 `CircleModel` converter on a small controlled TFLite file with two external buffers. |
| `modern.circle` | 1200 | `027c42633bdfb95c9d9d24b3478010f3aabf1071a82c1143f5048663938b53e7` | `flatc -b` with 0.10, then patched absolute custom-options offset and appended five known bytes. Structural control only. |

## Schema and family

- FlatBuffers. Use the schema-driven progressive reader in `lazy/flatbuffers`.
  The existing TFLite reader is the closest integration reference. TFLite also
  has inline and external buffers. Circle has its own namespace, signed enum
  values, union discriminators, subgraph slots and compression field.
- Netron has a Circle reader and generated schema. It accepts the
  `flatc` JSON rendering as a convenience. The binary probe should use CIR0.
- The official schema is suitable for package data. The layout requires the
  existing FlatBuffers parser and can use existing FlexBuffers and ZIP
  extractors when a bounded, independently verified child is available.

## Identification

- Bytes `[4,8)` are `43 49 52 30` (`CIR0`, E5). Bytes `[0,4)` are the
  little-endian u32 offset from file start to the Model table. All checked
  files are ordinary, non-size-prefixed FlatBuffers. TFLite uses `TFL3`;
  training metadata has its own `CTR0` identifier.
- With at most the first 4 KiB available, check that a complete root pointer
  is at least 8, four-byte aligned and within the file; use a signed i32 at
  the root to locate its vtable. Check the vtable header, table extent, and
  available referenced root fields before giving a structure match. A shared
  vtable may follow the table. Missing bytes during a partial read and
  contradictory present bytes are separate outcomes.
- Use `Rank.STRUCTURE` for a valid discriminator and bounded framing. If
  enough bytes exist for `CIR0` but not for the structural check, the probe
  can report magic-only evidence. The extension is a weak hint when content
  is unavailable. An apparent ZIP footer is optional and plays no role in
  Circle identification.

## File map

Offsets are zero-based and intervals are half-open. These ordered maps cover
every byte of the convolution sample and of the ONE external-buffer control.
FlatBuffers fields and padding can interleave with payloads. The structure
row grouping includes intrinsic table member padding.

| Sample | Offset | Length | Name and encoding | Evidence |
| --- | ---: | ---: | --- | --- |
| conv2d | 0 | 8 | Root pointer and CIR0 | E5 |
| conv2d | 8 | 2 | Zero padding | E4 |
| conv2d | 10 | 70 | Vtable, Model and buffer descriptors through buffer 4's data count | E5 |
| conv2d | 80 | 4 | Buffer 4, F32 bias | E5; E3 by shape |
| conv2d | 84 | 2 | Zero padding | E4 |
| conv2d | 86 | 18 | Buffer descriptors through buffer 3's data count | E5 |
| conv2d | 104 | 8 | Buffer 3, two F32 weights | E5; E3 by shape |
| conv2d | 112 | 444 | Remaining tables, vectors and strings; zero padding at [136,138), [185,188), [196,198), [389,392), [554,556) | E5/E4 |
| ONE external | 0 | 8 | Root pointer and CIR0 | E5 |
| ONE external | 8 | 6 | Zero padding | E4 |
| ONE external | 14 | 440 | Vtables, tables, vectors and strings; interleaved zero padding | E5/E4 |
| ONE external | 454 | 10 | Zero fill from last string terminator to first external span, including FlatBuffer trailing fill | E4 |
| ONE external | 464 | 4 | External buffer 1, F32 value 1 | E5 from descriptor; E3 from source bytes |
| ONE external | 468 | 12 | Zero padding to next 16-byte boundary | E4 |
| ONE external | 480 | 12 | External buffer 2, F32 values 2, 3, 4 | E5 from descriptor; E3 from source bytes |
| ONE external | 492 | 4 | Final zero padding | E4 |

Other files reduce to the FlatBuffer prefix, payload intervals below, and
zero padding observed by annotation. Metadata-adjacent unreferenced buffers
remain opaque. Coverage is accounted bytes, including named opaque
payloads, and does not imply semantic decoding.

| Sample | Distinct payload spans | Structure / zero padding / payload bytes |
| --- | --- | --- |
| conv2d | [80,84) bias; [104,112) weights | 528 / 16 / 12 |
| explorer | None | 647 / 25 / 0 |
| training sample | [84,168) and [180,196) opaque; [224,864) F32 weights | 608 / 20 / 740 |
| training tparam | [144,236) embedded CTR0; [248,332) and [344,360) opaque; [384,1024) F32 weights | 674 / 22 / 832 |
| ADD control | [80,84) F32 constant | 384 / 28 / 4 |
| ONE external | [464,468) and [480,492) external F32 constants | 437 / 43 / 16 |
| Modern control | [192,210) synthetic GGML; [224,226) compression marker control; [1184,1189) opaque external options | Options missed by the annotator were checked through their table references. See Inferences. |

## Structures

All scalars are little-endian. Slots below are vtable field IDs. For a table
at `t`, its vtable begins at `t - i32(t)` and starts with two u16s
(vtable byte size, table byte size). Field `n` uses the u16 at vtable
offset `4 + 2*n` if present. A zero or absent entry returns the schema
default. Nonzero entries address the field relative to `t`. References are
u32 relative to the reference slot itself. Vectors start with a u32 count
then the elements; table vectors contain u32 references. Strings use a
u32 byte count followed by bytes and a NUL terminator (E5).

| Table | Slots, types and defaults that affect parsing |
| --- | --- |
| `Model` | 0 version u32; 1 opcodes vector; 2 subgraphs vector; 3 description string; 4 buffers vector; 5 legacy metadata indices i32 vector; 6 metadata vector; 7 signature definitions vector. |
| `SubGraph` | 0 tensors vector; 1/2 input/output i32 vectors; 3 operators vector; 4 name; 5 deprecated signed-byte data format; 6 debug metadata index i32 default −1. |
| `Tensor` | 0 i32 shape vector; 1 signed-byte TensorType; 2 buffer u32; 3 name; 4 quantization table; 5 bool is_variable; 6 sparsity table; 7 i32 shape signature; 8 bool has_rank; 9 variant tensors; 10 signed-byte compression type default NONE. |
| `Buffer` | 0 inline u8 vector; 1/2 absolute offset and length u64, default 0. |
| `OperatorCode` | 0 deprecated opcode i8; 1 custom name; 2 version i32 default 1; 3 extended opcode i32. |
| `Operator` | 0 opcode index u32; 1/2 i32 input/output vectors; 3/4 first options union; 5 inline custom u8 vector; 6 signed-byte format; 7 bool mutation vector; 8 i32 intermediates; 9/10 external custom offset/size u64; 11/12 second options union; 13 debug metadata index i32 default −1. |
| `Metadata` / `SignatureDef` | Metadata 0 name, 1 buffer u32. SignatureDef 0/1 input/output TensorMap vectors; 2 key string; 3 deprecated tag; 4 subgraph index u32. Each TensorMap has alias and u32 tensor index. |

A union is a u8 discriminator plus a u32 relative reference. Use the
discriminator's numeric value from reflection. Circle's first options union
has a gap before 247–254, so the tag is not an ordinal into the reflection
array. For example, 248 is RunModelOptions and 254 is InstanceNormOptions
(E5). The second options union includes StableHLO tables with signed i64
fields. Quantization and sparsity also use typed unions.

## Tensors

- The per-subgraph tensor table supplies name, shape, optional shape signature
  with −1 unknown dimensions, rank flag, and dtype. Buffer slot 0 is the
  sentinel. Other slots may legally be empty (e.g. the explorer graph).
  Quantization vectors store per-tensor or per-axis scale and zero point
  plus quantized_dimension. Details tags are 1 CustomQuantization,
  2 MXQuantization and 3 BlockwiseQuantization in Circle 0.10. Preserve
  sparsity metadata, including index-vector types.
- Inline data starts four bytes after the vector count. The schema requests
  16-byte alignment. Actual payload offsets include 104 (convolution weight)
  and 180 (training buffer 4); alignment alone cannot reject a file (E3).
  Circle external offset and length address the *Circle file origin*. A value
  greater than 1 selects an external range. Zero is the default and 1 is the
  converter's transient placeholder. ONE 1.30.0 pads external payload starts
  and the final extent to 16 bytes. Use the declared length rather than
  including the padding. Calculate each extent with checked bounds.
- Schema signed bytes `FF FE FD FC FB FA F9` represent −1 through −7:
  UINT4, GGML_Q4_0, GGML_Q4_1, GGML_Q8_0, GGML_Q8_1, MXFP4, MXINT8.
  Map standard names through existing pparse dtypes (e.g. FLOAT32→F32,
  BFLOAT16→BF16, INT4→I4, UINT4→U4). Dense ordinary fixed-width data use
  shape product times element width for validation; stored length comes from
  the buffer span. For uncompressed dense INT4/UINT4, the luci writer places
  the first value in the low nibble, the second in the high nibble and uses
  ceiling(n/2) bytes. Sign-extend INT4 nibbles (official writer and reader).
- The bundled GGML definitions use 32-element blocks at 18, 20, 34 and 36
  bytes respectively for Q4_0, Q4_1, Q8_0 and Q8_1 (published layouts).
  ONE's examined loader demonstrates Q4_0 and Q8_0 bindings. Circle-produced
  Q4_1 and Q8_1 constants were not verified. Keep bytes lazy and use the
  raw span as authoritative. MX describes activation storage and
  MXQuantization.axis, with no stored exponent-scale tensor per the schema.
  For strings, luci writes i32 count, count+1 buffer-relative i32 offsets,
  then the strings. A real writer-produced string sample was not checked.
- NONE=0 and HUFFMAN=1 are E5 schema values. The 0.10 control proves the
  flag and payload framing only; its two data bytes are synthetic and have
  no compression meaning. Retain flagged data as opaque and suppress
  uncompressed size checks. Sparse and other specialized payloads likewise
  need their own validated decoding rules.

## Graph

Operators index `Model.operator_codes`. Circle's ONE helper uses the
signed deprecated byte unless it equals 127, which selects the extended
i32 opcode at and above 127. The convention is consistent with an omitted
extended field for legacy INSTANCE_NORM (−2) and a 127/extended pair for
StableHLO. The checked legacy helper rejects deprecated value −1; retain
raw values when a code is inconsistent or unknown. Netron's max-based rule
can select ADD for a negative code with a default extended value (E3/E5).

Inputs and outputs are ordered local tensor indices; preserve the `-1`
optional input sentinel without forming an edge. Preserve named signatures,
and represent control-flow subgraph references as indices. RUN_MODEL is
opcode −8 with union tag 248; its options carry a relative `location` and
`signature` whose empty value denotes the target's default entry. The
modern control validates the layout only. Custom options use the u8 vector
or an absolute u64 offset/length with the same >1 threshold as Buffer.
Format 0 denotes FlexBuffers. The five-byte range control proves location
and length only, so its payload stays opaque.

## Provenance metadata

`Model.description` held `ONE-tflite2circle` in all four public files.
Treat it as reported text without inferring a producer version. Resolve
metadata names through their buffer index, including otherwise unclaimed
buffers and deprecated metadata indices. `CIRCLE_TRAINING` in the public
tparam example points to buffer 6 at [144,236). The official CTR0 schema
parses that byte range into ModelTraining version 1, optimizer SGD, learning
rate 0.001, two epochs and batch size 64. The two other unreferenced blobs
with identical lengths in the training pair remain opaque.

## Companion files and dependencies

External buffer and custom-options ranges are in the same extraction, with
offsets relative to its start even when the model is nested. A RUN_MODEL
path is a dependency reference and can be reported without resolving or
opening it. ONE nnpackage supplies a separate packaging layer.
Netron has an optional trailing ZIP reader. None of the public files
checked here has an archive. Enable nested ZIP only with an independently
verified directory and bounded archive range; keep unexplained tails opaque.

## Schemas

Use a pinned, editable `data/fbs/circle/schema.fbs` with the copyright and
license header. Generate `schema.json` via `flatc -b --schema` followed
by `flatc -t --strict-json ../reflection.fbs -- schema.bfbs`, with the
recipe kept beside the schema. No generated language bindings or upstream
runtime dependency are required. The separately identified CTR0 metadata
schema can use the same reflection path if nested decoding is implemented.

## Inferences

- E5: Schema JSON reading and byte annotation agree on root, graph and
  buffer positions for the public fixtures. The CONV_2D weight and bias
  lengths and both external constant lengths agree with tensor shape (E3).
- E4: The ONE writer's tail is exactly two ordered descriptor ranges with
  intervening and final zero fill. Its first eight source bytes and alignment
  alone cannot describe the tail; the measured fields and contents do.
- E5: 0.10 JSON decoding follows the 248 and 254 option tags to their
  tables. FlatBuffers 23.5.26's annotator reports those tags invalid and
  misses the reachable tables at [544,588) and [640,648). The pparse
  reader looks union members up by value and follows both.
- E5: The official training schema consumes the CTR0 slice returned via
  the public Model metadata indirection. The Model-level and training
  payload versions are independent.

## Implementation

`view/circle.py` (`Circle`, `CircleTraining`) over `lazy/flatbuffers` with `CIRCLE_OPTIONS`; `pparse circle view PATH`.
It subclasses the TFLite view and replaces the schema, the opcode rule, the type table and the file map.
`view/fbs.py::extents` walks every reachable object by schema and gives the file map its exact vtable, table,
vector, string and payload extents. It reproduces the structure / padding / payload totals of the table above on
the four public samples (`tests/unit/test_circle_parser.py`, lab README in `tests/labs/circle`). Buffers that
neither a tensor nor known metadata refers to are reported as `opaque`.

## Open questions / next session

- Obtain a writer-generated HUFFMAN sample plus a documented decoder before
  deriving decoded lengths or exposing decoded values.
- Obtain genuine GGML_Q4_1/Q8_1, sparse, and string constants to compare with
  the published layouts. The modern GGML and compression controls establish
  framing only.
- Find a Circle producer sample with an attached ZIP before attributing any
  unexplained tail to that format. Older 0.0–0.2 writer samples would extend
  the compatibility evidence.

## Test vectors

| File | Root / vtable offsets | Subgraphs / tensors / ops | Key assertions |
| --- | --- | --- | --- |
| conv2d | 24 / 10 | 1 / 4 / 1 | CONV_2D [0,1,2] → [3], F32 weights [104,112), bias [80,84). |
| explorer | 24 / 10 | 1 / 5 / 3 | ADD [0,1] → [2], two SQRT consumers of 2, graph outputs [3,4], no data payloads. |
| training sample | 24 / 10 | 1 / 3 / 1 | FC [0,1,−1] → [2]; 10×16 F32 weights at [224,864). |
| training tparam | 28 / 10 | 1 / 3 / 1 | Same FC; CTR0 in buffer 6 [144,236). |
| ADD controls | 28 / 14 | 1 / 3 / 1 | Constant [80,84); one digest and version 0 across eight archived schemas. |
| ONE external | 28 / 14 | 1 / 3 / 1 | ADD [0,1] → [2]; two lazy ranges [464,468), [480,492); 16-byte placement. |
| Modern control | 36 / 16 | 1 / 4 / 4 | Dtypes [−1,−6,−2,−7]; opcodes [−2,−8,169,32]; tags 254 and 248; second-union concatenate dimension 1; HUFFMAN marker; custom options [1184,1189). |

Reproduce the public checks with `flatc -t --strict-json --defaults-json
circle_schema.fbs -- sample.circle` and `flatc --annotate circle_schema.fbs --
sample.circle` using schema 0.10. Independently follow the root's Buffer
table vector to cross-check inline offsets. For the external control, create
a TFLite ADD with constant shapes [1] and [3], two offset/size placeholders
of 1, and an empty output buffer slot. Patch each pair to contiguous
file-relative payloads with 16-byte starts, containing little-endian F32
[1] and [2,3,4], and run the ONE 1.30.0 converter with its TFLite 2.16.1 and
Circle 0.8 schemas. The converter rewrites the offsets in the Circle
output. For a source-level harness, call `load_offsets`, `model_build`, and
`finalize` on the official `CircleModel` implementation and write `base()`
through `size()`.

[schemas]: https://github.com/Samsung/ONE/tree/342395fc0d6bf29e2ea939ef0a7eced18d677f81/res/CircleSchema
[schema]: https://github.com/Samsung/ONE/blob/342395fc0d6bf29e2ea939ef0a7eced18d677f81/res/CircleSchema/0.10/circle_schema.fbs
[writer]: https://github.com/Samsung/ONE/blob/13084e4b734058cadc590e321c0b7669fbaf06df/compiler/tflite2circle/src/CircleModel.cpp
[op-reader]: https://github.com/Samsung/ONE/blob/13084e4b734058cadc590e321c0b7669fbaf06df/compiler/mio-circle08/src/Helper.cpp
[constants]: https://github.com/Samsung/ONE/blob/13084e4b734058cadc590e321c0b7669fbaf06df/compiler/luci/export/src/CircleTensorExporter.cpp
[importer]: https://github.com/Samsung/ONE/blob/342395fc0d6bf29e2ea939ef0a7eced18d677f81/circle-mlir/circle-mlir/lib/import/src/CircleImport.cpp
[train-schema]: https://github.com/Samsung/ONE/blob/13084e4b734058cadc590e321c0b7669fbaf06df/runtime/libs/circle-schema/include/circle_traininfo.fbs
[train-tool]: https://github.com/Samsung/ONE/tree/342395fc0d6bf29e2ea939ef0a7eced18d677f81/tools/circle_plus_gen
[loader]: https://github.com/Samsung/ONE/blob/13084e4b734058cadc590e321c0b7669fbaf06df/runtime/onert/core/src/loader/CircleLoader.cc
[ggml]: https://github.com/Samsung/ONE/blob/13084e4b734058cadc590e321c0b7669fbaf06df/runtime/3rdparty/ggml/src/ggml-common.h
[netron]: https://github.com/lutzroeder/netron/blob/dd82f5d/source/circle.js
[conv]: https://github.com/Samsung/ONE/blob/13084e4b734058cadc590e321c0b7669fbaf06df/runtime/tests/nnfw_api/res/autocompilation/conv2d.circle
[explorer]: https://github.com/Samsung/ONE/blob/342395fc0d6bf29e2ea939ef0a7eced18d677f81/tools/model_explorer_circle/tests/test.circle
[training]: https://github.com/Samsung/ONE/blob/342395fc0d6bf29e2ea939ef0a7eced18d677f81/tools/circle_plus_gen/example/sample.circle
[tparam]: https://github.com/Samsung/ONE/blob/342395fc0d6bf29e2ea939ef0a7eced18d677f81/tools/circle_plus_gen/example/sample_tparam.circle
