# FORMAT: executorch

Status: graph   Updated: 2026-12-23
(graph = plans, tensors and segments checked on the public `mv2.pte`; mutable/external tensors, full instruction
validation and complete coverage are open; delegate payloads stay opaque)
Blocked: none
2026-12-18 implementation progress: official `program.fbs` and
`scalar_type.fbs` were recovered from upstream main with the accompanying BSD
license. Their SHA-256 hashes are respectively
`2f4299137290608eb5eb749f56f91782a7f4dd8dcf643c057df6ef081c18b3ab` and
`e4ba7fb4992ad81295a5d37e0b35e16dbb4b053c2a3ac943dd6e44ab3c36407d`;
`flatc` 23.5.26 generated the reflection schema. The ET12 probe and view parse
programs, inline constants, extended-header segment ranges, and raw kernel
arguments. Three tiny `flatc` fixtures in `tests/labs/executorch` cover inline
data, a manually constructed 24-byte extended header with a segment, and a
kernel call. These synthetic fixtures do not replace producer-generated
programs. The view checks the extended header before parsing and bounds
FlatBuffer references to `program_size`; it also projects control-flow
instruction fields and exposes inline or segmented delegate payloads without
decoding them. The public `mv2.pte` was subsequently retrieved to scratch
storage: one plan, 1,603 values, 573 tensor records, 314 constant references,
and one 14,155,952-byte segment. A separately generated flatc Python reader
confirmed the plan and segment counts and 264 monotonic constant offsets;
supported constant tensor bytes match the file ranges. The sample is not
included in the repository because its license is unstated. Mutable/external
tensors, full instruction validation and complete coverage remain open.
Producer(s): ExecuTorch `exir` (`to_edge(...).to_executorch()`, serializer `exir/_serialize/_program.py`); backend partitioners (XNNPACK, CoreML, Vulkan, QNN, Ethos-U, OpenVINO, Rockchip) embed delegate payloads        Extensions: .pte        Backlog: TASK-35

Resolution: "executorch" is the PyTorch ExecuTorch **program file** (`.pte`): a
FlatBuffers file (schema `program.fbs`, namespace `executorch_flatbuffer`,
`file_identifier "ET12"`, root `Program`) with an optional ExecuTorch-specific
"extended header" inserted at byte 8 and optional data segments appended after
the flatbuffer. It is bytecode (an instruction list over a value table that calls
named operator kernels and backend delegates), not native compiled code. Two
claims in `ident/extensions.py` (lines 249-262) are not supported by sources:
the note "custom AOT binary format (commonly .ptc or .pte) for compiled model
code" (no `.ptc` appears in the schema, docs or Netron; the real sibling
extension is `.ptd`, an external named-data file, see Companion files) and the
implied "compiled code" (the file holds an interpreted instruction stream; the
kernels live in the runtime). The `[/^....ET12/]` content regex there matches
Netron's registration (`source/view.js:7305`) and the schema.

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| https://raw.githubusercontent.com/pytorch/executorch/main/schema/program.fbs (accessed 2026-12-04; line numbers below are from the local raw copy) | official | full schema: `file_identifier "ET12"` l.13, `file_extension "pte"` l.15, `root_type Program` l.551, `Program` l.507, `DataSegment` l.474, `SubsegmentOffsets` l.487, `NamedData` l.499, `KernelTypes` union l.219, `EValue` l.234, `Operator` l.238, `InstructionArguments` union l.299, `Instruction` l.308, `BackendDelegate` l.350, `Chain` l.370, `ExecutionPlan` l.385, `Buffer` l.450 (`force_align: 16`, l.454), `BackendDelegateInlineData` l.464 | `constant_buffer` marked DEPRECATED, no new files after 2024-09-05 (l.519). Header comment lists Meta and Arm copyright |
| https://raw.githubusercontent.com/pytorch/executorch/main/schema/scalar_type.fbs (accessed 2026-12-04) | official | `ScalarType : byte` enum with values (l.11-43); "Must match runtime/core/portable_type/tensor_impl.h" (l.10) | |
| https://raw.githubusercontent.com/pytorch/executorch/main/schema/README.md (accessed 2026-12-04) | official | schema evolution rules: fields never removed, only appended/deprecated (l.32-38); an FC/BC-breaking change would get a new `file_identifier` (l.61-64) | explains why old files have fewer slots than the current schema |
| https://raw.githubusercontent.com/pytorch/executorch/main/docs/source/pte-file-format.md (accessed 2026-12-04) | official | file layout diagram (l.6-32), header byte map (l.56-80), worked hex example (l.82-97), segment alignment "typically 4096" (l.111-114), segment offsets relative to extended-header segment base (l.116-118) | little-endian everywhere (l.54) |
| https://raw.githubusercontent.com/pytorch/executorch/main/schema/extended_header.h and `extended_header.cpp` (accessed 2026-12-04) | official | `kHeaderOffset = 8` (h:34), magic `eh00`, size 4 (h:46-47), `kNumHeadBytes = 64` (h:28), field widths, minimum header length, reader checks (cpp:41-103) | BSD-style license header |
| https://raw.githubusercontent.com/pytorch/executorch/main/exir/_serialize/_program.py (accessed 2026-12-04) | official | writer: `_ExtendedHeader` (l.130-205; MINIMUM_LENGTH 24, EXPECTED_LENGTH 32, magic `eh00`), `segment_alignment: int = 128` default (l.387), header insertion after the `ET..` identifier with regex `ET[0-9a-zA-Z][0-9a-zA-Z]` (l.537) | |
| https://raw.githubusercontent.com/pytorch/executorch/main/runtime/COMPATIBILITY.md (accessed 2026-12-04) | official | forward/backward compatibility policy between `.pte` and runtime versions | not read in detail |
| https://raw.githubusercontent.com/pytorch/executorch/main/extension/flat_tensor/serialize/flat_tensor.fbs and `flat_tensor_header.h` (accessed 2026-12-04) | official | companion `.ptd` file: `file_identifier "FT01"` l.7, `file_extension "ptd"` l.8, root `FlatTensor` l.73; header magic `FH01` at offset 8 (h:45, h:30) | only identification facts taken |
| Netron `source/executorch.js`, `source/executorch-schema.js` (local checkout dd82f5d, accessed 2026-12-04) | RE (third-party reader; schema file is generated from the official `.fbs`) | registration `['.pte']` + `/^....ET12/` (`view.js:7305`); `Reader.open` identifier test (`executorch.js:380-386`); extended header parse (`:407-416`); constant tensor data lookup (`:363-371`); `blob()` seek by `segment_base_offset` (`:479-487`); delegate dispatch by backend id (`:430-468`) | Netron license MIT (Lutz Roeder). Marked "Experimental" (l.2). Needs PyTorch operator schemas (via `pytorch-metadata.json` + `python.Execution`) to split a kernel call's `args` into inputs and outputs (`:216-221`); tensors with `extra_tensor_info` or non-null `allocation_info` are rejected as not implemented (`executorch.js:347-376`) |
| https://huggingface.co/frost-beta/mobilenet-v2-executorch-cpu (accessed 2026-12-04) | public sample repo | single file `mv2.pte`, 14,235,056 bytes (HF `x-linked-size`); tags `executorch` | model card has no license field |
| https://docs.pytorch.org/executorch/stable/tutorial-xnnpack-delegate-lowering.html and the XNNPACK overview page (accessed 2026-12-04, via web search, pages not fetched) | official docs | script shape for exporting torchvision MobileNetV2 with `XnnpackPartitioner` to `mv2_xnnpack.pte` | folklore-grade until fetched; use for sample production only |

Netron reader: yes (`source/executorch.js`, `source/executorch-schema.js`; registered for `.pte` at `source/view.js:7305`).
Repo license: BSD (`LICENSE`, "BSD License For ExecuTorch", Meta); we may implement from the facts above; do not copy text or generated code.

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| File identifier `ET12`: the digits change only on a non-backwards-compatible format change (`pte-file-format.md` l.59-61). Reader code (`_program.py:537`) tolerates `ET[0-9a-zA-Z]{2}`; Netron accepts only `ET12` (`executorch.js:384`) | unknown mapping to ExecuTorch releases (open question) | n/a | mv2.pte (`ET12`) |
| `Program.version` (`uint`, "Schema version", `program.fbs` l.508-509): absent in the sample, so 0 | | | mv2.pte |
| Extended header `eh00`: `header_length` 24 (no `segment_data_size`) or 32 (with it); readers accept any length >= 24 and read `segment_data_size` only if length >= 32 (`extended_header.cpp:90-103`); current writer emits 32 (`_program.py:130-155`) | older writers emit 24 | `segment_data_size` appended later | mv2.pte has length 24 |
| Schema growth inside `ET12` | by schema rule appended fields only (`schema/README.md`) | `constant_buffer` deprecated (no use after 2024-09-05, l.519); `constant_segment`, `mutable_data_segments`, `named_data`, `ExtraTensorInfo`, `DelegateScratch`/`DelegateCall.scratch`, `device_index` fields are later additions (order of introduction unconfirmed) | mv2.pte vtable has no `mutable_data_segments` or `named_data` slot (see Inferences) |

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| none local (`find tests -iname "*.pte" -o -iname "*.ptc"` empty) | | | | | | |
| `mv2.pte` (not stored; only first and last 4 KiB read via HTTP Range into the scratchpad) | head-4KiB sha256 `cbd36da4bcfed81f...`; tail-4KiB sha256 `c3e04bbcd46bc9b4...`; whole-file hash not computed | 14,235,056 | `ET12`, `eh00` length 24, Program.version 0 | https://huggingface.co/frost-beta/mobilenet-v2-executorch-cpu/resolve/main/mv2.pte | not stated on the model card: do not commit | MobileNetV2 export; tool and command unknown (likely `exir` + XNNPACK/CPU, unconfirmed) |

- Larger public ExecuTorch `.pte` files exist under the "ExecuTorch Community" Hugging Face organisation (per the Getting Started guide, found via web search, not fetched); most are LLMs (large): do not download.
- To produce small, license-clean samples: `pip install executorch` (CPU), `torch.export.export` a 2-layer module, `executorch.exir.to_edge(...).to_executorch()`, write `exec_prog.buffer` (API names from the ExecuTorch tutorials; exact calls to be checked in Phase B). Variants worth producing for E2 differentials: with and without XNNPACK delegation, fp32 vs int8 quantized, a model with a control-flow op (to get `JumpFalseCall`), a model with mutable buffer (to get `mutable_data_segments`), `segment_alignment` variations.

## Schema and family
- Schema: official, FlatBuffers `.fbs` (`schema/program.fbs` + `schema/scalar_type.fbs`), BSD (Meta; Arm co-copyright in header), shippable under `src/thirdparty/pparse/data/fbs/executorch/` with the notices kept; render `schema.json` via the recipe in `data/fbs/README.md` (needs `scalar_type.fbs` via the `include`; `flatc` handles that). The delegate-payload schemas (`fb_xnnpack` `XN01`, `vkgraph` `VK00`) are bundled in Netron's `executorch-schema.js` and have official `.fbs` equivalents in the ExecuTorch backend dirs (not fetched).
- Netron reader: yes (`source/executorch.js`).
- Family (§4 catalog): FlatBuffers (u32 root offset at 0, identifier at 4). Parser to copy: `lazy/flatbuffers` (TFLite/MNN/RKNN schemas, `data/fbs/<name>/schema.json`, `probe` in `lazy/flatbuffers/__init__.py:222-232` which currently knows only `TFL3` and `.mnn`). Its union state exists for table unions (`state.py:180-201`), which `KernelTypes` and `InstructionArguments` need. No new container type is needed: segments are plain byte ranges in the same file.
- The `view/` layer to copy: `view/tflite.py`-style (tensors + operators + inputs/outputs) with differences listed under Graph.

## Identification
- Magic / signature: `ET12` at offset 4 (E5 from the schema `file_identifier`, E3 on one sample); optional `eh00` at offset 8 (`pte-file-format.md` l.46-49; E3 on one sample).
- Cheap structural checks (<=4 KiB head):
  - u32 LE root-table offset at 0 satisfies 8 <= root < file size (sample: 0x3c).
  - If `head[8:12] == b"eh00"`: `header_length = u32@12 >= 24` (E5 doc, E3 sample); `program_size = u64@16`; `segment_base_offset = u64@24`; if `header_length >= 32`, `segment_data_size = u64@32`. Arithmetic expected to hold (doc l.70-76, unconfirmed beyond the sample): `program_size <= segment_base_offset <= file size`, `segment_base_offset == 0` iff no segments, `segment_base_offset + segment_data_size == file size` (last segment has no trailing padding, l.75-76), `segment_base_offset` a multiple of the writer's `segment_alignment` (128 default, `_program.py:387`).
  - Root table: i32 at root is the soffset to its vtable (`vtable = root - soffset`); vtable has the Program slots at offsets 4,6,8,10,12,14,16,18 (`version`, `execution_plan`, `constant_buffer`, `backend_delegate_data`, `segments`, `constant_segment`, `mutable_data_segments`, `named_data`, from `executorch-schema.js` Program.decode); older files stop after the slot for `constant_segment`.
  - Tail 4 KiB: no footer; with segments, the tail is raw segment data (sample: float32-looking data). Not an identification signal.
- Distinguish from: other FlatBuffers files by the identifier at 4 (`TFL3` TFLite, `ARMN` Arm NN, MNN and RKNN have none); the companion `.ptd` file has `FT01` at 4 and `FH01` at 8 (so a `.ptd` must not be claimed as `.pte`); PyTorch `.pt`/`.ptl` zip archives start with `PK`. Netron registration also requires the 4 junk bytes then `ET12`.
- Probe design: Rank.STRUCTURE on `head[4:6] == b"ET"` and `head[6:8]` two alphanumerics (known schema only for `ET12`; report other digits as "ExecuTorch, unknown schema version") plus a plausible root offset; Rank.EXTENSION on `.pte`. Weak signals: `eh00` at 8 with consistent `program_size`/`segment_base_offset`, zero padding between header end and the vtable.

## File map
not covered in breadth pass. Source-stated outline (unconfirmed except where noted): `[0..3]` root offset, `[4..7]` `ET12`, optional `[8..8+header_length)` extended header (24 or 32 bytes), zero padding, the FlatBuffers data (vtables, tables, vectors, strings; inline `Buffer`/`BackendDelegateInlineData` vectors are 16-byte force-aligned), ends at `program_size`; zero padding up to `segment_base_offset`; segments in offset order, each aligned to the writer's `segment_alignment`, padding between them, no padding after the last. Sample (E3): header 8..0x1f, zeros 0x20..0x2b, vtable at 0x2c, root table at 0x3c, `program_size == segment_base_offset == 0x13500`, then 14,155,952 bytes of segment data to end of file (derived, `segment_data_size` field absent in this header).

## Structures
not covered in breadth pass. Extended header (little-endian, `pte-file-format.md` l.62-79, `extended_header.cpp:24-65`; E5 doc, E3 on the first three fields in mv2.pte):

| Offset in file | Width | Name | Notes |
| --- | --- | --- | --- |
| 8 | 4 | magic `eh00` | digits bump on incompatible change |
| 12 | 4 | header_length | includes magic and this field; >= 24; excludes trailing padding |
| 16 | 8 | program_size | from file offset 0, includes headers |
| 24 | 8 | segment_base_offset | from file offset 0; 0 if no segments |
| 32 | 8 | segment_data_size | only if header_length >= 32 |

Program tables (field names, types, slot numbers) are in `program.fbs`; ship the schema rather than a table here. Points a parser must handle (all from the schema comments, unconfirmed on bytes): `DataSegment.offset` is relative to `segment_base_offset` (`pte-file-format.md` l.116-118); `Program.constant_segment` is a `SubsegmentOffsets {segment_index, offsets[]}` where `offsets[i]` is the start of constant `i` inside segment `segment_index`, index 0 reserved for non-constant tensors (`program.fbs` Program comments); `BackendDelegateDataReference {location: INLINE|SEGMENT, index}` selects `backend_delegate_data[index]` or `segments[index]` (l.326-345); `NamedData {key, segment_index}` names segments for sharing with `.ptd` files.

## Tensors
(source-stated, unconfirmed on bytes)
- Metadata: `EValue.val` union member `Tensor` in `ExecutionPlan.values`: `scalar_type` (ScalarType), `storage_offset`, `sizes[]`, `dim_order[]`, `requires_grad`, `data_buffer_idx`, `allocation_info {memory_id, memory_offset_low/high}`, `layout`, `shape_dynamism` (STATIC=0, DYNAMIC_BOUND=1, DYNAMIC_UNBOUND=2), `extra_tensor_info {mutable_data_segments_idx, fully_qualified_name, location SEGMENT|EXTERNAL, device_type, device_index}` (`executorch-schema.js:63-108`, `program.fbs` Tensor l.100-175). No per-tensor name in the base `Tensor` (names only through `extra_tensor_info.fully_qualified_name` or `named_data` keys): open question how to label tensors.
- Constant vs mutable: `data_buffer_idx > 0` with null `allocation_info` is a constant; other combinations are mutable/activation (`program.fbs` Tensor comment; Netron treats `data_buffer_idx > 0` as initializer, `executorch.js:63`).
- Data location: (a) deprecated inline `Program.constant_buffer[data_buffer_idx].storage`; (b) segments: `segments[constant_segment.segment_index]`, start = `segment_base_offset + segment.offset + constant_segment.offsets[idx]`, length = next offset minus this one (last = segment size minus offset) (Netron `executorch.js:363-371`, `:479-487`; the length rule is Netron's inference, not stated in the schema); (c) mutable initial values via `mutable_data_segments` and `extra_tensor_info`; (d) `EXTERNAL` location resolves through `named_data` keys into a `.ptd` file (schema comment; not verified).
- Alignment: tensor buffers inline are 16-byte aligned by the schema (`force_align: 16`) and may be rewritten to a larger value by the serializer (comment in `program.fbs`, `@executorch-tensor-alignment` marker); segments aligned to `segment_alignment`. Byte length = prod(sizes) * element size for plain types; packed types (`QUINT4X2`, `QUINT2X4`) need a rule not stated in the sources read (open question).
- dtype enum (`scalar_type.fbs` l.11-34, same in `executorch-schema.js:8-32`): BYTE=0 (u8), CHAR=1 (i8), SHORT=2, INT=3, LONG=4, HALF=5, FLOAT=6, DOUBLE=7, BOOL=11, QINT8=12, QUINT8=13, QINT32=14, BFLOAT16=15, QUINT4X2=16, QUINT2X4=17, BITS16=22, FLOAT8E5M2=23, FLOAT8E4M3FN=24, FLOAT8E5M2FNUZ=25, FLOAT8E4M3FNUZ=26, UINT16=27, UINT32=28, UINT64=29; values 8-10 and 18-21 are listed as not implemented (comments l.35-42). Mapping of the integer-width names to the Backlog decision-2 registry names is a Phase B task (the `BYTE`/`CHAR` naming mirrors PyTorch's `uint8`/`int8`: unconfirmed).
- Quantization parameters: the schema has no scale/zero-point fields on `Tensor`; where they live (probably as constants/ops around `dequantize`-style kernels) is unconfirmed: open question.

## Graph
(source-stated, unconfirmed on bytes)
- Shape: `Program.execution_plan[]` = one entry point (method) each; each plan has a `values` table (`EValue` union: Null, Int, Bool, Double, Tensor, String, IntList, DoubleList, BoolList, TensorList, OptionalTensorList = types 1..11, `executorch-schema.js:191-208`), `inputs[]`/`outputs[]` (indices into `values`), `operators[] {name, overload}`, `delegates[]`, and `chains[]`; each chain has `instructions[]` and its own `inputs`/`outputs` (`executorch-schema.js:370-398` (Chain l.370, ExecutionPlan l.382)). Netron emits one graph per (plan, chain).
- Node: `Instruction.instr_args` union: KernelCall (`op_index`, `args[]`), DelegateCall (`delegate_index`, `args[]`, optional `scratch[]`), MoveCall (`move_from`, `move_to`), JumpFalseCall (`cond_value_index`, `destination_instruction`), FreeCall (`value_index`) (`program.fbs` l.299-306 and tables above). Netron skips Move/JumpFalse/Free when drawing (`executorch.js:132-137`).
- Edges: positional value indices into `values`; for a KernelCall the `args` list holds inputs then outputs concatenated, and where inputs end needs the operator's schema (arity of arguments and returns). Netron gets this from PyTorch's operator registry (`executorch.js:216-221`), i.e. it cannot render an op whose schema it lacks. A pparse view without torch needs a shipped operator-signature table (Netron's `pytorch-metadata.json` is a candidate source, license MIT: unverified for this use) or exposes raw `args` with `in/out unknown`.
- Control flow: flat instruction list with a program counter; `JumpFalseCall` jumps to an instruction index; there are no nested subgraphs. Delegated regions appear as `DelegateCall` nodes whose payload is an embedded backend-specific blob (below).
- Delegate payloads (`BackendDelegate {id, processed: BackendDelegateDataReference, compile_specs[]}`), recognised by Netron by id string and magic (`executorch.js:430-468`, backend readers): `XnnpackBackend` (header `XH00` at payload offset 4, then flatbuffer `XN01`, constants offsets, `executorch.js:511-540`, schema id at `executorch-schema.js:955`), `VulkanBackend` (flatbuffer `VK00`, `:757-795`, `executorch-schema.js:1509`), `QnnBackend` (u32 magic 0x5678ABCD, `:1099-1112`), `EthosUBackend` (`vela_bin_stream` at offset 0, `:1135-1145`), `CoreMLBackend`, `OpenvinoBackend`, `RockchipBackend` (no magic test seen). These are nested formats (`embedded:<format>`), each its own parsing task; XNNPACK-delegated models keep their weights in the delegate payload or in named data rather than in `constant_segment`.

## Provenance metadata
not covered in breadth pass. Known candidates: `ExecutionPlan.name` (method name), `container_meta_type {encoded_inp_str, encoded_out_str}` (pytree specs of the Python I/O), `Chain.stacktrace[] -> FrameList -> Frame {filename, lineno, name, context}` (optional per-instruction source locations), `BackendDelegate.id` and `compile_specs[] {key, value}`, `Program.version`. No producer/version string was seen in the schema.

## Companion files and dependencies
- `.ptd` ("flat tensor", `FT01` + `FH01` header) external data files hold weights referenced by `NamedData` keys / `ExtraTensorInfo.location == EXTERNAL` (sources above; shared across several `.pte` files). pparse would need a second small FlatBuffers schema (`flat_tensor.fbs`, BSD) if these are in scope; likely a separate task, not a blocker for `.pte` itself.
- Containers without a pparse parser: none (FlatBuffers parser exists; segments are byte ranges in the same file; no HDF5/zip). No `pparse-cont:` task needed.
- Embedded formats: delegate payloads listed under Graph (XNNPACK and Vulkan are FlatBuffers, QNN/Ethos-U/CoreML are other blobs).

## Schemas
Not shipped yet. Plan: `data/fbs/executorch/program.fbs` + `scalar_type.fbs` (upstream `main`, 2026-12-04; record upstream commit hash when copying) with `schema.json` rendered per `data/fbs/README.md`.

## Inferences
| Claim | Evidence | Level | Counter-evidence checked |
| --- | --- | --- | --- |
| mv2.pte is an `ET12` Program file with an extended header | `head[4:8] == "ET12"`, `head[8:12] == "eh00"`; matches schema identifier and doc l.43-49 | E3 | one sample only; first 4 KiB only |
| Extended header of mv2.pte is the 24-byte form: `header_length = 24`, `program_size = 0x13500`, `segment_base_offset = 0x13500` | bytes at 12, 16, 24 read little-endian; matches doc field map (l.62-79) | E3 | file size 14,235,056 > `segment_base_offset`, so segments follow (consistent); not checked: bytes at 0x13500 (outside first/last 4 KiB) |
| Root offset 0x3c is a valid FlatBuffers root: soffset at 0x3c is 0x10, vtable at 0x2c has size 16, table size 24, slot offsets (0,4,8,12,16,20) | self-consistent arithmetic over head bytes; slots correspond to Program fields 1..5 (`version` absent = default 0; no `mutable_data_segments`/`named_data` slots) | E3 | slot-to-field mapping uses Netron's `Program.decode` slot numbers (4..18), not parsed with the schema |
| `segment_base_offset` 0x13500 is a multiple of 128 (writer default alignment) but not of 4096 | arithmetic; `_program.py:387` default 128 vs doc l.111-112 "typically 4096" | E3 | docs and writer disagree on "typical" alignment: readers must use the header value, never assume 4096 |
| Tail 4 KiB of the file is segment payload with no trailing padding | 4 KiB read is float32-looking data to the last byte; doc l.75-76 | E1 | |

## Open questions / next session
- Parse the whole of `program.fbs`-driven structure on a sample (needs `schema.json` rendered and `lazy/flatbuffers` extended for `file_identifier ET12`, enum/union handling, and `[ubyte]`/`[uint64]` vectors); check `constant_segment.offsets` tile the segment (E4).
- Whether the `Tensor` size rule "length = next offset - offset" is exact or whether the writer pads each constant (alignment `constant_tensor_alignment`, `_program.py:331-352`); check on a small model.
- How quantization parameters are represented (ops vs tensor fields) and byte layout of `QUINT4X2`/`QUINT2X4`.
- Which ExecuTorch release maps to which schema slots; sample set across versions (needs the pip release history; not researched).
- Operator signatures without torch (needed to split KernelCall args); evaluate Netron's `pytorch-metadata.json`.
- Whether `.pte` files exist with `ET13` or other digits (writer regex allows them).
- Delegate payload parsing scope per backend; `.ptd` support scope.
- Tool and command used to produce mv2.pte; sha256 of the whole file (not downloaded).

## Test vectors
Per sample (only mv2.pte, first 4 KiB, E3): root offset 0x3c; identifier `ET12` at 4; `eh00` at 8; header_length 24; program_size 0x13500; segment_base_offset 0x13500; vtable 0x2c; file size 14,235,056; tensor, op counts and coverage: not measured.

Priority note: Phase A: status=identified schema=official netron=yes samples=public blockers=none family=FlatBuffers effort=M
