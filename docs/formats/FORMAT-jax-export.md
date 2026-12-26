# FORMAT: jax-export

Status: graph   Updated: 2026-12-16
Blocked: none for the wrapper and MLIR extraction
Producer(s): `jax.export.export(...)` then `Exported.serialize()` (JAX, `jax/_src/export/serialization.py`; `serialization_version` and `calling_convention_version` are in the file)        Extensions: `.jax`, `.jax_export`, `.jax_exported` (these three are Netron's registration; JAX itself returns a `bytearray` and does not name a file, **not verified**)        Backlog: TASK-95

Resolution: a JAX Export file is a **FlatBuffers** buffer with root table `jax_export.serialization.Exported`
(schema `serialization.fbs` in the JAX repo) that holds the function's signature (input/output abstract
values, pytree definitions, shardings, platforms, effects) and the program itself as **serialized MLIR
bytecode** (StableHLO) in `mlir_module_serialized`. It is not a Flax checkpoint (FORMAT-flax.md, TASK-36). The
schema has **no file identifier**, so identification is by extension and structure only. Found missing by the
Netron gap list (TASK-81).

Priority note: Phase A: status=researched schema=official netron=yes samples=none blockers=container:MLIR bytecode (TASK-46) for the program body family=FlatBuffers effort=S

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| https://raw.githubusercontent.com/jax-ml/jax/main/jax/_src/export/serialization.fbs (accessed 2026-12-09; 5113 bytes, sha256 d2f3b6bb4fac...) | official | the whole schema; `namespace jax_export.serialization`, `root_type Exported` (l.217); the header comment says the Python bindings are generated with `flatc --python --gen-onefile` | Apache-2.0 (The JAX Authors, 2023). No `file_identifier` line |
| Netron `source/jax.js` (146 lines), `source/jax-schema.js` (227) (local checkout 280e6cc7, accessed 2026-12-09) | RE (third-party reader) | detection (`jax.js:9-18`: **any** buffer that `flatbuffers.BinaryReader.open` accepts, gated only by the registered extensions), decode as `Exported` (l.23), MLIR child (`module.mlirbc`, l.24-36), dtype table (l.105-129) | MIT. Registered `['.jax', '.jax_export', '.jax_exported']` at `view.js:7339`; README lists "JAX" as experimental |
| FORMAT-flax.md (this repo) | internal | "not to be confused with" note | |

Netron reader: yes.

The [JAX 0.12.1 schema](https://github.com/jax-ml/jax/blob/jax-v0.12.1/jax/_src/export/serialization.fbs) (Apache-2.0, accessed 2026-12-16) is the pinned layout. The [JAX export documentation](https://docs.jax.dev/en/latest/export/export.html) describes StableHLO portable artifacts and their compatibility.

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| `Exported.serialization_version` (u16, id 0) | 13 from JAX 0.12.1; `jax_version` string (id 26) records the producer | fields appended at the end of the table over time (shardings by index, abstract meshes, `jax_version` come after `vjp`) | three CPU exports |
| `calling_convention_version` (u16, id 14) | same | observed 10 | three CPU exports |

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| float32.jax | 93859d91d569accdd65a605d435b4f3ce80a6bba90dff945f150e6fc6598b450 | 964 | 13 | local synthetic | project fixture | CPU JAX 0.12.1, `JAX_PLATFORMS=cpu python -I tests/labs/jax_export/generate.py` |
| int32.jax | de40ea21e4bf1025832b423412312728782b5d8be5db91100143cc7b7042230d | 964 | 13 | local synthetic | project fixture | same |
| bool.jax | b555bfcf06f308a9d945443f2aed433c3849357d6b73c8d6c9976c4faadb64a4 | 964 | 13 | local synthetic | project fixture | same |

`flatc --strict-json --raw-binary -t schema.fbs -- SAMPLE` agrees with
`jax.export.deserialize` on the signature (E5). The stored dtype is 10 for
f32 and 3 for i32. The bool field is omitted and inherits its schema
default of 0. No one-based adjustment is needed.

## Schema and family
- Schema: official `.fbs`, Apache-2.0, shippable under `data/fbs/jax_export/`. Includes enums `PyTreeDefKind`, `DType` (30 values), `MemorySpace`, `AxisType`, `ShardingKind`, `DisabledSafetyCheckKind`, and tables `PyTreeDef`, `AbstractDevice`, `AbstractMesh`, `PartitionSpec`, `NamedSharding`, `AbstractValue`, `Sharding`, `Effect`, `DisabledSafetyCheck`, `Exported`.
- Netron reader: yes.
- Family (§4): FlatBuffers; parser to copy `lazy/flatbuffers` (schema-as-data). `Exported.vjp` is a nested `Exported` (recursive table): the generic state must bound recursion depth.

## Identification
- Magic / signature: none (no file identifier).
- Cheap structural checks: u32 root offset at 0 in range; root vtable sane; vtable has at least the slots up to `serialization_version` and `function_name`; `serialization_version` small non-zero; `function_name` is a printable string; optionally `mlir_module_serialized` starts with the MLIR bytecode magic `4D 4C EF 52` ("ML\xefR", FORMAT-mlir.md) once the vector is located.
- Distinguish from: every other identifier-less FlatBuffers file (MNN, RKNN, TFLite without `TFL3` in old files): by extension plus the `Exported` slot pattern and the nested MLIR magic. Netron's own detection is looser (any FlatBuffers) and would claim any file with these extensions.
- Probe design: Rank.MAGIC (not STRUCTURE: no signature) for extension plus structure including the nested bytecode magic; weak signal: extension alone = Rank.EXTENSION.

## File map
| Offset | Length | Region | Evidence |
| --- | --- | --- | --- |
| 0 | 260 | FlatBuffers prefix, tables, vectors and alignment | E5 |
| 260 | 4 | MLIR signed-byte vector count | E5 |
| 264 | 455 (f32/i32), 453 (bool) | StableHLO MLIR child extraction | E5: exact match to producer's module bytes |
| 719 (f32/i32), 717 (bool) | 245 or 247 | Remaining FlatBuffers tables, vectors and alignment | E5 |

The offsets apply to the three vectors above. They are located from table
slot 13 and its uoffset in other files. FlatBuffers layout may reuse and
interleave objects. These spans describe wrapper versus child ownership.

## Structures
`Exported` (root; vtable ids, byte slot = 4 + 2*id; Netron `jax-schema.js:196-227` and the `.fbs` agree on order):

| id | Field | Type |
| --- | --- | --- |
| 0 | serialization_version | uint16 |
| 1 | function_name | string |
| 2 | in_tree | PyTreeDef |
| 3 | in_avals | [AbstractValue] |
| 4 | out_tree | PyTreeDef |
| 5 | out_avals | [AbstractValue] |
| 6 | nr_devices_short | int16 |
| 7 | in_shardings | [Sharding] |
| 8 | out_shardings | [Sharding] |
| 9 | platforms | [string] |
| 10 | ordered_effects | [Effect] |
| 11 | unordered_effects | [Effect] |
| 12 | disabled_checks | [DisabledSafetyCheck] |
| 13 | mlir_module_serialized | [byte] |
| 14 | calling_convention_version | uint16 |
| 15 | module_kept_var_idx | [uint16] |
| 16 | uses_global_constants | bool |
| 17 | vjp | Exported (recursive) |
| 18 | nr_devices | uint32 |
| 19 | unique_avals | [AbstractValue] |
| 20 | unique_abstract_meshes | [AbstractMesh] |
| 21 | unique_named_shardings | [NamedSharding] |
| 22-25 | in_avals_idxs, out_avals_idxs, in_shardings_idxs, out_shardings_idxs | [uint32] (indices into the `unique_*` tables, newer files) |
| 26 | jax_version | string |

(Slot ids derived from Netron's byte offsets 4..56 step 2; the two lists were not diffed line by line beyond the order.) `AbstractValue`: kind, shape:[string] (strings so that symbolic dimensions fit), dtype, memory_space, weak_type.

## Tensors
No weights. The model is a function with typed inputs and outputs: `in_avals`/`out_avals` give dtype and shape per argument. Constants are inside the MLIR module (or passed as arguments; `uses_global_constants`).
- dtype is the schema's `DType` enum: bool 0, i8 1, i16 2, i32 3, i64 4, ui8 5, ui16 6, ui32 7, ui64 8, f16 9, f32 10, f64 11, c64 12, c128 13, bf16 14, i4 15, ui4 16, f8_e4m3b11fnuz 17, f8_e4m3fn 18, f8_e4m3fnuz 19, f8_e5m2 20, f8_e5m2fnuz 21, f0 22, f8_e4m3 23, f8_e3m4 24, f8_e8m0fnu 25, f4_e2m1fn 26, key_fry 27, key_rbg 28, key_unsafe_rbg 29. Registry mapping (decision-2) needs F8 and F4 variants and PRNG key types: add there, not locally.
- **Netron discrepancy**: `jax.js:105-129` maps `aval.dtype` 1 to bool, 2 to int8, ..., 11 to float32, which is the schema's value **plus one** (schema bool = 0, f32 = 10), and throws for values above 22. Either Netron's table is stale/wrong or an older schema numbered them differently. The schema is the authority; Phase B must settle it on a sample (E2: export an f32 and an i32 function).

## Graph
The JAX Export layer has no graph; the graph is the MLIR module (StableHLO ops) in `mlir_module_serialized`. A pparse view would show the signature (inputs/outputs from avals) and delegate the body to the MLIR bytecode parser (TASK-46); Netron does the same (`jax.js:25-36`, falls back to an inputs/outputs-only graph when the module is absent or unrecognised).

## Provenance metadata
`jax_version`, `function_name`, `serialization_version`, `calling_convention_version`, `platforms`, `nr_devices`, `disabled_checks`, `ordered_effects`/`unordered_effects`.

## Companion files and dependencies
- MLIR bytecode: child extraction handed to the scanner; depends on TASK-46 (`pparse mlir`, `.mlirbc` is its binary sub-artifact). No new `pparse-cont:` task.
- `in_tree`/`out_tree` pytree definitions carry `custom_auxdata` bytes whose encoding is JAX-internal (opaque).
- `in_shardings`/`out_shardings` may hold `hlo_sharding_proto` bytes (an XLA protobuf, opaque unless the XLA `.proto` is added).

## Schemas
Use the JAX 0.12.1 schema under `data/fbs/jax_export/` and reflection JSON rendered with `flatc`.

## Inferences
| Claim | Evidence | Counter-evidence checked |
| --- | --- | --- |
| The file is a FlatBuffers `Exported` without a file identifier. | E5: the pinned schema and the producer samples agree. | none |
| Netron's dtype table is shifted by one against the schema. | E3: two sources in the same Netron checkout (`jax.js` vs `jax-schema.js` enum) disagree; the JAX `.fbs` agrees with the schema file. | flatc and three CPU JAX exports agree with the pinned schema |

## Open questions / next session

- Locate producer samples before format version 13 and map their version history.
- Custom pytree aux data and XLA sharding protobuf fields remain opaque.
- Independently measuring every FlatBuffers object and alignment span: the walker
  now records them (yannt-t9l, `lazy/flatbuffers/state.py` `extents()`); this view does
  not use them yet.

## Test vectors

All three CPU exports have one shaped input and output of length 2 and
calling convention 10. The wrapper and child spans account for 964/964
bytes. This is ownership coverage. The MLIR parser independently reports
decoded coverage within the child.
