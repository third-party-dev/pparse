# FORMAT: mlir

Status: complete   Updated: 2026-12-15
(Implemented in `lazy/mlir`, `view/mlir.py` and `pparse mlir view`. Every byte of a bytecode file is in a decoded section, table entry or IR op, or in a padding or opaque region with an exact extent. Non-builtin dialect custom encodings (apart from the VHLO tensor codes) and the properties of ops without a layout below stay opaque. Measured coverage is in Test vectors.)
Blocked: none (external IREE parameter archives are companion files; see Companion files)
Producer(s): MLIR bytecode writer in LLVM (`mlir-opt --emit-bytecode`, `Operation.write_bytecode` in the Python bindings), seen from MLIR 18, 19 and 24; StableHLO portable artifacts (`StableHLO_v1.22.0`, via `jax.export`); torch-mlir and IREE pipelines; TOSA.        Extensions: .mlirbc (binary), .mlir, .mlir.txt, .txt (text)        Beads: yannt-6vq (was Backlog TASK-46)

## Resolution (read first)

One `ident/extensions.py` entry ("mlir") covers two kinds of artifact:

1. **`.mlirbc` is MLIR bytecode**, a binary container: magic, version, producer string, then length-prefixed typed sections. It is the "compact serialized form" in the MLIR LangRef. The parser targets this form, and the rest of this document describes it.
2. **`.mlir`, `.mlir.txt` and `.txt` hold the MLIR textual IR**. This is a programming-language text, not a storage format, and has no magic or version. It is treated the way [FORMAT-dot.md](FORMAT-dot.md) treats DOT: identify it, keep the whole file as one text region, and extract no tensors. A bare `.txt` is ambiguous with every other text file, so it only counts when the content heuristic also matches.
3. **StableHLO** is an MLIR dialect, not a separate file format. Its portable artifacts are MLIR bytecode in the versioned `vhlo` dialect, with the producer string `StableHLO_vX.Y.Z` (confirmed on `jax_export.vhlo.mlirbc`).
4. **TOSA FlatBuffers** (`.tosa`, [FORMAT-tosa.md](FORMAT-tosa.md)) and **IREE `.vmfb`** are other formats. Only the `tosa.*` dialect inside MLIR belongs here (`squeezenet.mlirbc`).
5. **JAX export** files ([FORMAT-jax-export.md](FORMAT-jax-export.md), yannt-fk5) embed MLIR bytecode as the FlatBuffers byte vector `mlir_module_serialized`. In the sample, a u32 length of 814 sits at offset 368 and the magic at 372. That parser hands this vector over as a child extraction.

## Sources

| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| https://mlir.llvm.org/docs/BytecodeFormat/ (fetched 2026-12-04, as a summary) | official | Magic, PrefixVarInt, top-level layout, sections, alignment byte `0xCB`, dialect versioning | No numeric section IDs on the page; they come from Netron/LLVM and are confirmed on bytes |
| https://mlir.llvm.org/docs/LangRef/ (fetched 2026-12-04) | official | Three forms of MLIR: text, in-memory, serialized | Basis of the text/bytecode split |
| `llvm-project/mlir/lib/Bytecode/{Reader,Writer}/*.cpp`, `mlir/include/mlir/Bytecode/Encoding.h` | official reference implementation (Apache-2.0 WITH LLVM-exception) | Section IDs, version constants, builtin dialect encodings | Not read directly. Netron cites it, and its MLIR 24 build wrote the samples |
| Netron `source/mlir.js` (clone of `main` taken 2026-12-15 into the scratchpad; 29470 lines) | RE (MIT, Lutz Roeder) | Full bytecode reader: `EncodingReader` l.6733-6890, `AttrTypeReader` l.7076-7264, `StringSectionReader` l.7266, `PropertiesSectionReader` l.7307, `ResourceSectionReader` l.7385, `BytecodeReader` l.7619-8188, builtin dialect `readType`/`readAttribute` l.19702-20015, VHLO `readType`/`readAttribute` l.11984-12221, text sniffing l.13-50 | Each field that Netron's reader names below was confirmed by the independent walker (`tests/labs/mlir/walk.py`). The line numbers differ from the 2026-12-04 checkout (dd82f5d) |
| Netron `test/models.json` | RE | 5 public `.mlirbc` samples with Netron's expected format string (e.g. `"MLIR Bytecode v6"`) | 3 of them were downloaded; see Samples |
| StableHLO `docs/bytecode.md` (fetched 2026-12-04) | official | "StableHLO uses the MLIR Bytecode Format for serialization" | Confirmed by the producer string and the `vhlo` dialect in the jax sample |
| JAX 0.12.1 (`jax._src.interpreters.mlir`, `jaxlib.mlir.ir`, `jax.export`) | official tool, used as the oracle | Wrote all 49 generated samples. `ir.Module.parse(bytes)` re-reads them for the oracle JSON | Lab only; see `tests/labs/mlir/README.md` |

## Versions

| Format version | Producer versions | Differences from previous (confirmed on bytes unless marked) | Samples |
| --- | --- | --- | --- |
| 0 | MLIR24 writer with `desired_version=0` | Base layout. A dialect entry is a plain string index. Op names are string indices. Block args are `type, loc` varint pairs | `*.v0.mlirbc` |
| 1 (`kDialectVersioning`) | MLIR24 writer; MLIR18 (`squeezenet.mlirbc`) | Dialect entry `(name<<1 \| hasVersion)`, followed by a nested section with id 7 when the flag is set | `*.v1`, squeezenet |
| 2 (`kLazyLoading`) | MLIR24 writer | Each region of an op isolated from above is wrapped in a nested section with id 4, so it is length-delimited and can be skipped | `*.v2` |
| 3 (`kUseListOrdering`) | MLIR24 writer | One byte, `hasUseListOrders`, follows the block arguments. Op mask bit 0x20 is allowed. Use-list order payloads never appear in the samples (all 0) | `*.v3` |
| 4 (`kElideUnknownBlockArgLocation`) | MLIR24 writer | Block arg is `(type<<1 \| hasLoc)` with an optional loc. The dialect section carries the total op-name count before the op groups | `*.v4` |
| 5 (`kNativePropertiesEncoding`) | MLIR24 writer | Op name entry is `(string<<1 \| wasRegistered)`. Properties section 8 is present. Op mask 0x40 selects a properties index (registered ops) | `*.v5` |
| 6 | MLIR19, MLIR24 (current default), StableHLO 1.22 | No layout difference from v5 in any sample (the v5 and v6 files from the MLIR24 writer are the same size and differ only in the version byte; see Inferences) | `*.v6`, `*.vd`, model, resnet50, jax |

Netron accepts versions 0 to 6 (`kVersion = 6`, `kMinSupportedVersion = 0`, l.7694-7700). The MLIR24 writer emitted all of 0-6 when asked.

Text form: there is no version and no magic.

## Samples
Generated samples are reproducible with `tests/labs/mlir/generate.py` (jax 0.12.1, CPU). Hashes are in `tests/labs/mlir/observations.json`. They are not committed. The location attributes in the jax sample hold the generator's absolute path.

| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| `{empty,func,dense,resource,unregistered,locs}.v{0..6,d}.mlirbc` (48 files) | observations.json | 80-406 | 0-6 (`vd` = writer default = 6) | generated | own | `ir.Module.parse(text).operation.write_bytecode(f, desired_version=N)`, MLIR24.0.0git |
| `jax_export.vhlo.mlirbc` | observations.json | 814 | 6 | generated | own | `jax.export.export(jax.jit(f))(...).mlir_module_serialized`, producer `StableHLO_v1.22.0` |
| `model.mlirbc` | `d33f22c6…6533` | 418011 | 6 | Netron issue #1044 attachment 17179955 | unknown (public attachment) | `MLIR19.0.0git`; torch-mlir with IREE `util`/`stream`. Weights are external `#stream.parameter.named` |
| `resnet50.mlirbc` | `caaf8318…8aa6` | 148459 | 6 | attachment 24273184 | unknown | `MLIR19.0.0git`; IREE `hal`/`linalg`/`arith`/`tensor`. Weights are external parameters |
| `squeezenet.mlirbc` | `f7012715…6c30` | 5001310 | 1 | attachment 24284768 | unknown | `MLIR18.0.0git`; TOSA. 52 inline `dense<>` weights + 8 `array<>` attrs, 4995924 bytes in all |
| `dtypes/*.mlirbc` (14 one-attribute files) | - | <120 | 6 | scratch differential, not in the lab | own | one `"foo.c"() {v = dense<...>}` per element type, used for the storage rules in Tensors |

## Schema and family
- Schema: none. The container and the builtin dialect encodings are defined by LLVM C++ code and the prose spec. Each dialect defines its own custom attr/type encoding (`BytecodeDialectInterface`). Nothing can be shipped as a schema. The layout is hand-written in `meta.py`, with tables for the builtin dialect codes (and later VHLO).
- Netron reader: yes, for both forms (`source/mlir.js`, registered for `.mlir`, `.mlir.txt`, `.mlirbc`, `.txt`).
- Family (§4): partitioned proprietary container. The outer layer is a sequence of length-delimited typed sections, like a TLV chunk stream. Inside are index tables that tile a sibling section (attr/type offsets tile the attr/type section, resource offsets tile the resource section). The closest parser to copy is `lazy/om` (partition table creating unloaded partitions), with `lazy/gguf` for the KV/table walk (but not its state structure, see SKILL §9).

## Identification
- Magic: `4D 4C EF 52` ("ML\xEFR") at offset 0. **E5** (spec, Netron's two checks, all 52 samples).
- Structural checks within the first 4 KiB: a PrefixVarInt version at offset 4 (one byte in every sample: `0x01`..`0x0D` for 0..6), then a NUL-terminated producer string. All producers seen were printable ASCII of 13-17 bytes, NUL included. The first section header follows it: id byte with `id & 0x7F < 9`, then a varint length that fits the file size. The first section was id 1 (dialect) in every sample. Do not require it: readers must accept any order. **E4**.
- Tail: no trailer. The last section was id 0 (string, v0-4) or id 8 (properties, v5-6). Nothing to check.
- Distinguish from: LLVM bitcode (`BC\xC0\xDE`, general knowledge, unconfirmed), TOSA/IREE FlatBuffers (identifier at offset 4, not magic at 0), JAX export (FlatBuffers with the MLIR magic at an inner offset). No registered pparse format starts with `ML\xEF`.
- Probe design:
  - `Rank.STRUCTURE`: magic, a version in 0-6, a producer that ends with NUL within 256 bytes, and a first section header that is in range. The reason reads `"MLIR bytecode v6 (MLIR24.0.0git)"`.
  - `Rank.MAGIC`: magic with an unknown version (> 6) or a malformed tail. The reason names the problem.
  - Text form: `Rank.EXTENSION` for `.mlir`/`.mlir.txt`, raised to a weak content match by Netron-style regexes (`module {`, `func.func @`, `%x = "d.op"`, `tensor<...>`, `loc(`) over the head. `.txt` matches only when the regexes match (never on the extension alone). **E1-E2**.

## File map
Every byte of a bytecode file falls in one of these regions. Example: `resource.vd.mlirbc` (361 bytes, v6).

| Offset | Length | Name | Type/Encoding | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| 0 | 4 | magic | `4D 4C EF 52` | E5 | no (Phase B only) |
| 4 | 1 | version | PrefixVarInt = 6 | E5 | no |
| 5 | 14 | producer | `"MLIR24.0.0git\0"` | E5 | no |
| 19 | 2 | section header: id 1, len 22 | byte + varint | E4 | no |
| 21 | 22 | dialect section | see Structures | E4 | no |
| 43 | 2 + 24 | attr_type_offset (id 3) | | E4 | no |
| 69 | 2 + 58 | attr_type (id 2) | 13 attrs, 5 types | E4 | no |
| 129 | 2 + 50 | ir (id 4) | | E4 | no |
| 181 | 2 + 9 | resource_offset (id 6) | | E4 | no |
| 192 | 3 | resource header: `0x85` (id 5, align flag), len 42, align 16 | | E4 | no |
| 195 | 13 | padding | `0xCB` × 13 up to 208 (16-aligned, from file start) | E3/E2 | no |
| 208 | 42 | resource (id 5) | 2 blob entries; blob data at 224 (16 B) and 242 (8 B) | E4 | no |
| 250 | 2 + 90 | string (id 0) | 12 strings | E4 | no |
| 342 | 2 + 17 | properties (id 8) | 4 entries | E4 | no |

The sections tile to EOF in all 52 files (`tiles: true`). The writer's section order was always 1, 3, 2, 4, 6, 5, 0, then 8 for v≥5. The string table comes last, so a truncated file has no names.

## Structures

### Primitive encodings (E5: spec + Netron + walker on 52 files)
- **PrefixVarInt** (unsigned, up to 64 bits). Let `b0` be the first byte.
  - `b0 & 1`: the value is `b0 >> 1` (one byte).
  - `b0 == 0`: the value is the next 8 bytes, little-endian (9 bytes in total).
  - Otherwise: with `t` trailing zero bits in `b0` (1 ≤ t ≤ 7), the varint is `t+1` bytes long, and the value is `LE(bytes) >> (t+1)`.
  - This is **not** LEB128, so `ctx.read_varint()` must not be used. A format-local helper reads the whole varint before consuming (peek `b0`, compute the length, read it).
- **Signed varint**: zigzag, `(n >> 1) ^ -(n & 1)`.
- **Flagged varint**: `(value << 1) | flag`. Used for op names (v≥5), dialect names (v≥1), block args (v≥4), optional attrs, attr/type entry sizes, region count/isolated, block op count/hasArgs.
- **Section**: `u8 idAndAlign`, `varint length`, and when `idAndAlign & 0x80`, `varint alignment` (a power of 2) plus `0xCB` padding up to the alignment. Then `length` bytes of payload. The alignment is relative to the start of the bytecode buffer, which is the extraction start for an embedded buffer. In a 38-build differential that shifted the resource section one byte at a time, the payload always started on an absolute multiple of 16. The writer omits the flag when the payload would already be aligned (`shift12`, `shift28`). Sometimes the alignment varint itself gives alignment, with 0 pad bytes (`shift11`, `shift27`). Section ids: 0 string, 1 dialect, 2 attr_type, 3 attr_type_offset, 4 ir, 5 resource, 6 resource_offset, 7 dialect_version (nested only), 8 properties. Ids ≥ 9 are invalid. Required: 0-4 always, 8 when v≥5 (Netron l.7663-7670). The writer also emitted 5 and 6 when empty: resource_offset is the single byte `01` (0 external groups) and resource has length 0.

### Header

| Off | Width | Name | Evidence |
| --- | --- | --- | --- |
| 0 | 4 | magic `ML\xEFR` | E5 |
| 4 | varint | version (0-6 known) | E5 |
| var | NUL-terminated | producer | E5 |

### String section (id 0), E4 (tiles in 52/52)
`varint count`, then `count` varint sizes **in reverse order** (the size of the last string comes first). Then the string bytes in index order, each including its terminating NUL. The bytes run exactly to the end of the section. Strings are referenced by index everywhere: dialect names, op names, StringAttr values, resource keys.

### Dialect section (id 1), E4 (tiles), E3 (the op count field equals the entries found in 27/27 v≥4 files)
- `varint numDialects`, then one entry per dialect:
  - v<1: `varint nameStringIdx`.
  - v≥1: `varint (nameStringIdx<<1 | hasVersion)`. When the flag is set, a nested section with id 7 follows. Its payload is defined by the dialect. builtin and func write `03` (varint 1), and so does the TOSA sample. VHLO wrote no version section.
- v≥4: `varint totalOpNames`.
- Op-name groups until the end of the section: `varint dialectIdx`, `varint n`, then `n` entries. An entry is `varint stringIdx` (v<5) or `varint (stringIdx<<1 | wasRegistered)` (v≥5). The full op name is `dialect + "." + string`. Op names are numbered in file order across groups.

### Attr/type offset section (id 3) and attr/type section (id 2), E4 (tiles), E3 (every entry consumed exactly its size, 52/52 files, 28,000+ entries)
- Offset section: `varint numAttrs`, `varint numTypes`. Then groups for the attributes (`varint dialectIdx`, `varint n`, `n × varint (size<<1 | hasCustomEncoding)`) until `numAttrs` entries are read, then the same for types.
- The attr/type section is the concatenation of the entries: all attrs, then all types, at cumulative offsets. Attr index `i` and type index `j` are what every other structure references.
- Entry without custom encoding: the textual assembly form as a NUL-terminated string. Size = text length + 1. Examples: IREE `#stream.parameter.named<"model"::"mmdit.pos_embed.proj.weight"> : tensor<1536x16x2x2xf16>`, and `#hal.*`/`#linalg.*` attrs in resnet50.
- Entry with custom encoding: dialect-defined. The builtin dialect starts with `varint code`. Other dialects (vhlo, torch, ...) also start with a varint code in practice, but their tables are per dialect.

**Builtin attribute codes** (layout from Netron l.19821-19997; the ✓ codes were decoded on the samples):

| Code | Name | Payload | Seen |
| --- | --- | --- | --- |
| 0 | ArrayAttr | `varint n`, n × attr ref | ✓ |
| 1 | DictionaryAttr | `varint n`, n × (name attr ref, value attr ref) | ✓ |
| 2 | StringAttr | string ref | ✓ |
| 3 | StringAttrWithType | string ref, type ref | |
| 4 | FlatSymbolRefAttr | string ref | ✓ |
| 5 | SymbolRefAttr | string ref, `varint n`, n × string ref | |
| 6 | TypeAttr | type ref | ✓ |
| 7 | UnitAttr | - | ✓ |
| 8 | IntegerAttr | type ref, then APInt: width ≤8 → 1 byte; ≤64 → signed varint; else `varint words` + words × signed varint | ✓ |
| 9 | FloatAttr | type ref, APFloat bits as APInt of the float's width | ✓ |
| 10 | CallSiteLoc | attr ref callee, attr ref caller | |
| 11 | FileLineColLoc | attr ref (filename StringAttr), varint line, varint col | ✓ |
| 12 | FusedLoc | `varint n`, n × attr ref | ✓ |
| 13 | FusedLocWithMetadata | as 12 + attr ref | |
| 14 | NameLoc | attr ref name, attr ref child | ✓ |
| 15 | UnknownLoc | - | ✓ |
| 16 | DenseResourceElementsAttr | type ref, `varint resourceHandle` | ✓ |
| 17 | DenseArrayAttr | type ref (element), `varint count`, `varint blobLen`, blob | ✓ |
| 18 | DenseIntOrFPElementsAttr | type ref (shaped), `varint blobLen`, blob | ✓ |
| 19 | DenseStringElementsAttr | type ref, `varint isSplat`, (1 or numElements) × string ref | ✓ |
| 20 | SparseElementsAttr | type ref, attr ref indices, attr ref values | |
| 21 | DistinctAttr | attr ref | |
| 22 | FileLineColRange | attr ref filename, `varint n`, n × varint | ✓ (jax) |

**Builtin type codes** (Netron l.19702-19818):

| Code | Type | Payload | Seen |
| --- | --- | --- | --- |
| 0 | IntegerType | `varint (width<<2 \| signedness)`, where signedness is 0 signless, 1 signed, 2 unsigned | ✓ |
| 1 | index | - | ✓ |
| 2 | FunctionType | `varint n` + type refs, `varint m` + type refs | ✓ |
| 3/4/5/6/7/8 | bf16/f16/f32/f64/f80/f128 | - | ✓ (f16, f32) |
| 9 | complex | type ref | ✓ (dtypes) |
| 10 / 11 | memref / memref with memory space | [attr ref memspace], `varint rank` + signed-varint dims, type ref, attr ref layout | |
| 12 | none | - | |
| 13 | RankedTensorType | `varint rank`, rank × signed varint dims (dynamic = −2^63, not seen), type ref | ✓ |
| 14 | RankedTensorType with encoding | attr ref, then as 13 | |
| 15 | tuple | `varint n` + type refs | |
| 16/17 | unranked memref (± memspace) | | |
| 18 | UnrankedTensorType | type ref | |
| 19 | VectorType | as 13 | ✓ (resnet50) |
| 20 | VectorType with scalable dims | `varint n`, n bytes flags, then as 13 | |
| 21-32 | tf32, f8E5M2, f8E4M3, f8E4M3FN, f8E5M2FNUZ, f8E4M3FNUZ, f8E4M3B11FNUZ, f8E3M4, f4E2M1FN, f6E2M3FN, f6E3M2FN, f8E8M0FNU | - | 24 ✓ (dtypes) |
| 33 | token | - | |

**VHLO** (StableHLO portable artifacts): types start with a varint code from Netron's table (l.11984-12099). For example, `20` RankedTensorV1Type has the same payload as builtin 13, `4` is f32 and `14` is IntegerSI64. Decoded by hand on `jax_export.vhlo.mlirbc`: type `29 05 09 11 07` = tensor<2x4xf32>. Attribute code `15` TensorV1Attr = type ref + `varint len` + blob, with the same storage as builtin dense: `1f 0d 09 0000003f` is a 0-d f32 0.5. **E2** (one sample plus Netron). VHLO op names carry a version suffix (`vhlo.add_v1`, `vhlo.dot_general_v2`).

### Resource offset section (id 6) and resource section (id 5), E4 (tiles), E3 (handle and length arithmetic)
- Offset section: `varint numExternalGroups`, then per external group `string ref key` + a group body. After that, dialect groups run to the end of the section: `varint dialectIdx` + group body. A group body is `varint n`, then n × (`string ref key`, `varint entrySize`, `u8 kind`), where kind 0 is blob, 1 bool and 2 string.
- The resource section is the concatenation of the entries in that order. Each entry is exactly `entrySize` bytes:
  - **Blob**: `varint alignment`, `varint dataSize`, `0xCB` padding up to the alignment (from the file start), `dataSize` bytes. In `resource.vd`, weight0 has align 16, size 16, pad 14 and data at 224; weight1 has align 2, size 8 and data at 242.
  - Bool: one byte.
  - String: string ref.
  - A zero-size entry is allowed for dialect groups (declared but empty).
- `DenseResourceElementsAttr.resourceHandle` indexes the dialect resources in declaration order across all dialect groups. In both resource samples, handle 0 → `weight0` (tensor<4xf32>, 16 bytes) and handle 1 → `weight1` (tensor<2x2xf16>, 8 bytes). The textual form's leading 4-byte alignment word is not stored; it becomes the `alignment` varint.
- External groups (`numExternalGroups > 0`) never appear in the samples. Their keys name an external resource handler, not a file.

### Properties section (id 8, v≥5), E4 (tiles)
`varint count`, then count × (`varint size`, `size` bytes). An op with mask bit 0x40 whose op name was registered stores `varint propertiesIndex` into this table. An unregistered op stores an attr ref to a DictionaryAttr instead. The payload is op-specific: the generated `readProperties` writes the op's inherent attributes in a fixed order, as attr refs or as optional attr refs (`(idx<<1)|present`). Hand-checked examples, **E2**:
- `builtin.module` is `07 01 01`: sym_name = attr 3>>1 = 1 (`'res'`), sym_visibility absent, dlti absent (builtin version 1).
- `stablehlo.constant` is `0f`: value = attr 7, the dense constant.
- `func.func` is `01 07 01 01 09 01 01`: function_type = attr 3 and sym_name = attr 4 (`'main'`), the rest absent.

The same modules written at v4 put these attributes in attr dictionaries instead (`{'sym_name' = 'res'}`). Pairs of v4 and v5+ files are therefore an oracle for per-op property decoding.

### IR section (id 4), E4 (tiles in 52/52, including 18125 ops in model.mlirbc), E3 (num_values check below)
- Top level: one block header, `varint (numOps<<1 | hasArgs)`, then the ops (normally one `builtin.module`).
- **Op**:
  - `varint opNameIdx`
  - `u8 mask`, with bits 0x01 attrs, 0x02 results, 0x04 operands, 0x08 successors, 0x10 regions, 0x20 use-list orders, 0x40 properties
  - `varint locAttr`
  - [0x01: `varint dictAttr`]
  - [0x40: `varint propIdx` (registered, v≥5) or `varint dictAttr`]
  - [0x02: `varint n`, n × `varint typeIdx`]
  - [0x04: `varint n`, n × `varint valueIdx`]
  - [0x08: `varint n`, n × `varint blockIdx`]
  - [0x20, v≥3: use-list orders, Netron l.7964-7985, not seen]
  - [0x10: `varint (numRegions<<1 | isolated)`]
  - The op's regions follow immediately, before the next op.
- **Region**: when v≥2 and the op is isolated, the region is wrapped in a nested section with id 4 (length-delimited). Inside: `varint numBlocks`, where 0 means an empty region with nothing more. Otherwise `varint numValues`, then the blocks.
- **Block**:
  - `varint (numOps<<1 | hasArgs)`
  - When hasArgs: `varint numArgs`, and per arg `varint (typeIdx<<1 | hasLoc)` [+ `varint loc`] (v≥4) or `varint type, varint loc` (v<4). Then, for v≥3, `u8 hasUseListOrders` (always 0 in the samples).
  - Then the ops.
- **Values**: each region numbers its values from 0 in order: block args, then op results, block by block. An isolated region starts a new scope. A non-isolated nested region appends to the scope of its enclosing isolated region. Its `numValues` counts only its own blocks: in 847/847 regions, `numValues == Σ(block args + direct op results)`. Operand `valueIdx` indexes this scope. In `dense.vd`, `stablehlo.add` takes operands [0, 1] (the block arg and the first constant) and `func.return` takes [4] (the add).
- Unregistered ops (`foo.*`) are written as isolated (mask 0x14, flag 1), because the writer cannot prove otherwise.

## Tensors
MLIR tensors have no storage names. Data appears as constant attributes, referenced by ops through properties (v≥5) or attr dicts (v<5).

| Source | Where | Data extent | Evidence |
| --- | --- | --- | --- |
| `dense<…>` builtin attr 18 | attr/type section | `blob_offset = entry start + code + type ref + len varint`, `blobLen` bytes | E3: squeezenet's 52 dense tensors, e.g. tensor<96x7x7x3xf32> = 56448 B = 14112 × 4 |
| `array<…>` builtin attr 17 | attr/type section | count × element size | E3 (array<i64> 4 → 32 B) |
| `dense_resource<key>` builtin attr 16 | resource section blob | aligned blob of `dataSize` bytes | E3 |
| `dense<["..."]>` builtin attr 19 | string table | one string per element (or 1 if splat) | E3 (dtypes/str) |
| VHLO `TensorV1Attr` (vhlo attr 15) | attr/type section | as builtin 18 | E2 |
| IREE `#stream.parameter.named<"scope"::"key"> : tensor<…>` | ASM text attr | data in an external parameter archive (see Companion files) | E3 (683 entries; the shape/dtype text parses) |

Dense storage rules (from the 14-file dtype differential, **E2/E3**). Elements are little-endian, row-major.
- **Splat**: the blob holds exactly one element when the element count is > 1 (`dense<7.0> : tensor<8xf32>` → 4 bytes; `tensor<2x3xf32>` splat → 4 bytes).
- **i1**: bit-packed, LSB first, ⌈n/8⌉ bytes: `[1,0,1,1,0,0,0,0,1,1]` → `0d 03`. A splat i1 is one byte, `0xFF` or `0x00` (`dense<true> : tensor<5xi1>` → `ff`).
- **Other integer widths that are not a multiple of 8** (i4): one byte per element (`[1,2,3] : tensor<3xi4>` → `01 02 03`), i.e. ⌈bits/8⌉ bytes each.
- **index**: 8 bytes. **complex<T>**: 2 × T. **f8 types**: 1 byte. **bf16/f16**: 2 bytes.
- **Empty tensors** (0 elements): `blobLen` 0.
- nbytes check: `blobLen == numel × elemBytes`, or `== elemBytes` (splat), or i1 packed / i1 splat. Anything else is a mismatch: flag it and keep both values.

dtype mapping to registry names (pparse-dtypes, proposed):

| MLIR | pparse |
| --- | --- |
| i1 | BOOL (bit-packed: a layout field `packing="bits_lsb"` is needed) |
| i8/si8 | I8 |
| ui8 | U8 |
| i16/si16, ui16 | I16, U16 |
| i32/si32, ui32 | I32, U32 |
| i64/si64, ui64 | I64, U64 |
| index | I64 (storage) |
| f16 | F16 |
| bf16 | BF16 |
| f32 | F32 |
| f64 | F64 |
| complex<f32> | C64 |
| complex<f64> | C128 |
| f8E4M3FN | F8_E4M3 |
| f8E5M2 | F8_E5M2 |

The registry has no names for i4/i2/si4/ui4, the other f8 variants (FNUZ, B11FNUZ, E3M4, E8M0FNU), f4/f6, tf32, f80 or f128. Keep `mlir_type` as the source and leave `type` unset for these, while still computing `nbytes` from the MLIR storage rule. Record the gap on the pparse-dtypes record.

Shapes are signed varints. A dynamic dimension (`?`) is stored as INT64_MIN per LLVM (not seen; only static shapes in the samples). An unranked or dynamic tensor type on a dense attribute is invalid MLIR. Treat it as a mismatch.

## Graph
- An op node has: index, op name (`dialect.op`), `registered` (v≥5), result types, operand value indices, successor block indices, the loc attr, the attr dict and/or properties index, and nested regions → blocks → ops.
- Edges: operand `valueIdx` → the value in the current scope (block arg or op result; numbering in Structures/IR). The derived edge is `producer op result → consumer op operand`. Block args of a function entry block are the graph inputs. The operands of the terminator (`func.return`, `vhlo.return_v1`, `util.return`) are the outputs.
- Functions: ops whose name ends in `.func`/`func_v1` (`func.func`, `util.func`, `vhlo.func_v1`). The symbol name is `sym_name`: in the attr dict for v<5, in properties for v≥5. For v≥5, the per-op property layouts of a small set of ops (module, func.func, util.func, util.global, *.constant, tosa.const) are needed to name functions and to link constants to tensors. Validate each against the v4 twin from `generate.py`.
- Isolated regions (functions, modules) are length-delimited from v2 on, so they can be loaded on demand. Non-isolated nested regions (linalg.generic bodies, control flow) are sequential.
- This is a nested CFG/SSA structure (regions with blocks), not a flat DAG. The shared Graph view proposal (pparse-graph) covers nested subgraphs. The friction: block successors (CFG edges) and values that cross region boundaries need a representation.

## Provenance metadata
- `producer` string (header): `MLIR24.0.0git`, `MLIR19.0.0git`, `MLIR18.0.0git`, `StableHLO_v1.22.0`. **E5**.
- `version` (bytecode version). **E5**.
- Dialect list and dialect versions (nested section 7 payloads, raw). **E4**.
- Module attributes: the attr dict of `builtin.module` (jax: `mhlo.num_partitions`, `mhlo.num_replicas`, `jax.uses_shape_polymorphism`). The module `sym_name` (`@jit_f`, `@tiny`), in properties for v≥5.
- Locations: FileLineColLoc/FileLineColRange filenames carry **source file paths of the producer's machine**, and NameLoc names carry framework op paths (`jit(f)/dot_general`). Collect the distinct filenames as provenance.

## Companion files and dependencies
- **IREE external parameters**: `#stream.parameter.named<"scope"::"key">` names a parameter scope and key that the runtime resolves from a parameter archive (`.irpa`, or safetensors/gguf indexed by scope). The file holds no path. In `model.mlirbc` the scope is `"model"` and the keys are framework parameter names. With no reference to a file, the tensor's data node is a `missing companion` marker (scope, key, shape, dtype). Finding the archive (a scanner claim on the same directory, matched by key against an `.irpa`/safetensors index) is future work. pparse has no `.irpa` parser; no `pparse-cont:` task is created yet, because nothing at hand shows the archive format is needed beyond the key match (see Open questions).
- Embedded in: JAX export FlatBuffers (yannt-fk5), which depends on this parser.
- Embedded formats inside MLIR bytecode: IREE `hal.executable` binaries and similar can sit in dense i8 blobs or resources (not seen in the samples). Later, offer those blobs to the scanner as child extractions when they start with a known magic.

## Schemas
None shipped. The builtin attr/type code tables (and later VHLO) are constants in `lazy/mlir/meta.py`, with a comment pointing here.

## Inferences
- Magic, version and producer header: **E5** (spec + Netron + 52/52 samples).
- PrefixVarInt encoding: **E5** (spec + Netron). Every count and length decoded with it tiles.
- The section stream tiles to EOF, and sections are found by sequential walk: **E4** (52/52).
- Section alignment is relative to the bytecode start, with `0xCB` fill; the flag is omitted when the payload is already aligned: **E3/E2** (38-build shift differential; payload offsets ≡ 0 mod 16).
- Attr/type entries tile their section, and each decodes to exactly its size: **E4/E3** (52/52 files; 0 mismatches over builtin and ASM entries).
- String table: reverse-order sizes, NUL-terminated strings that tile: **E4**.
- The op-name count field (v≥4) equals the entries: **E3** (27/27).
- The region `numValues` equals args + results of its own blocks: **E3** (847/847).
- Dense blob lengths equal shape × element size, with the splat/i1/sub-byte rules: **E3** (squeezenet 52 tensors; 14-file dtype differential).
- The resource handle indexes the dialect resources in order: **E3** (two handles, sizes match the tensor types).
- v5 and v6 have the same layout: **E2**. The v5 and v6 files from the MLIR24 writer differ only in the version byte for all 6 modules. Netron has no v6 branch.
- Per-op property payloads are ordered inherent-attr refs: **E2** (three ops hand-decoded against the v4 twins). Not generic. Code them only per op, with the v4 twin as the test.
- VHLO type/attr codes: **E2** (one sample + Netron table).

## Implementation (yannt-6vq)

| Part | Where | Notes |
| --- | --- | --- |
| Probe | `lazy/mlir/__init__.py` | STRUCTURE: magic, version 0-6, NUL-terminated producer, first section header in range. MAGIC: the magic alone or an unknown version. EXTENSION: `.mlirbc`, and text names with the content heuristic (`.txt` needs 2 syntax lines). |
| Section walk | `MlirSectionHeader` | One header per step. Padding becomes `padding` regions. An unknown id, a bad alignment (not a power of two, or above 2^16), a pad byte other than `0xCB`, or a length above 2^40 ends the walk with an opaque suffix and a diagnostic. A section cut by the end of the data, or a file that ends before every required section, raises `EndOfDataException` with `pending` set, even when the length is final, so XML resume works when the file grows. |
| Tables | `MlirStrings`, `MlirDialects`, `MlirAttrIndex`, `MlirResources`, `MlirProperties` | Required queued children, each over its exact section range. Counts are bounded by the bytes left. |
| Attr/type entries | `MlirAttrTypeEntries` | Batches of 256 entries per step. Each entry decodes as ASM text, builtin codes, the VHLO tensor codes, or opaque bytes. Dense blobs become unloaded data nodes. |
| IR | `MlirBlockStart`, `MlirOp`, `MlirOpRegions` | One op per step. Isolated regions (v≥2) are unloaded children over the nested IR section. Other regions are required sequential children. Use-list orders stop the region with an opaque region. |
| Tensors, metadata, coverage | `lazy/mlir/model.py` `finish_root` | `tensors`, `metadata`, `regions` and `coverage` (`known` + `padding` + `opaque` = total) on the root. |
| Graph | `model.build_graph` | Nodes (with `parent` and `regions`), values `%scope.index`, edges `[producer, value, consumer, slot]`, and functions. Values are numbered per region. Isolated regions open a new scope. No recursion: a work list. |

Per-op property layouts (v≥5), each validated on the v4 twin of the same module (E2, `test_twins_agree_on_functions_and_constants`), in `model.PROPERTY_LAYOUTS`:

| Op | Layout (`opt` = `(idx<<1)\|present`) |
| --- | --- |
| `builtin.module` | opt sym_name, opt sym_visibility |
| `func.func` | opt arg_attrs, function_type, opt (unnamed; absent in every sample), opt res_attrs, sym_name; the two trailing optional fields are not read |
| `stablehlo.constant` | value |
| `vhlo.func_v1` | arg_attrs, function_type, res_attrs, sym_name, sym_visibility |
| `vhlo.constant_v1` | value |

Other ops keep their properties index and raw bytes (up to 256 B). The view reports their attr dict only.

Deviations from the plan:
- `util.func`, `util.global`, `tosa.const` and `arith.constant` property layouts are not coded, because no v4 twin exists for them (IREE and TOSA are not in the jax bindings). Their properties stay raw.
- Tensor names are the resource key, the IREE parameter key, or `attr<N>`. They are not derived from the owning op. The graph links each constant op to its value attribute (`attribute_refs`).
- VHLO attrs other than `TensorV1Attr` (code 15) and the VHLO string attr stay opaque (bounded by their entry size).
- Blobs that start with a known magic are not offered to the scanner yet.

## Open questions / next session
- Use-list order encoding (op mask 0x20, block `hasUseListOrders != 0`) never occurs in the samples. Write a sample with `--mlir-preserve-use-list-orders`-equivalent writer config, if the Python bindings expose it, before decoding it. Until then, the parser keeps the rest of such a region opaque.
- Dynamic dimension sentinel (INT64_MIN) on shapes: not seen. A `tensor<?x4xf32>` function arg sample would confirm it.
- External resource groups (`numExternalGroups > 0`) are not seen. Their entries are still bounded by `entrySize`.
- IREE parameter archives: get a small `.irpa` with matching keys, then decide whether a `pparse-cont: irpa` task is needed.
- Two Netron samples (`sd-clip-tank.mlirbc`, `stable_diffusion_3_medium.mlirbc`) were not downloaded (size unknown, both v6 per Netron).
- Text `.mlir`: only identification is planned. Extracting `dense<"0x…">` hex weights from text (squeezenet.mlir is 10 MB of such text) is possible but out of scope.

## Test vectors
From `tests/labs/mlir/observations.json`:

Measured by the parser (bytes: known / padding / opaque of total; `tests/unit/test_mlir_parser.py`):

| Sample | Version | Sections (id order) | Strings / attrs / types | Ops | Tensors | Coverage |
| --- | --- | --- | --- | --- | --- | --- |
| `empty.v0` | 0 | 1,3,2,4,6,5,0 | 3 / 2 / 0 | 1 | 0 | 80 / 0 / 0 of 80 (100%) |
| `dense.v4` | 4 | no section 8 | 13 / 23 / 6 | 7 | 3 dense | 397 of 397 (100%) |
| `dense.v6` | 6 | 1,3,2,4,6,5,0,8 | 10 / 15 / 6 | 7 | 3 dense (16 + 24 + 4 B splat) | 336 / 0 / 13 (properties) of 349 (96.3%) |
| `resource.v6` | 6 | same; resource aligned 16, pad 13 | 12 / 13 / 5 | 6 | 2 resource (data at 224 and 242) | 340 / 13 / 12 of 365 (93.2%) |
| `resource.v3` | 3 | no section 8; resource unpadded | 15 / 20 / 5 | 6 | 2 resource (data at 240 and 258) | 390 of 390 (100%) |
| `vhlo` (fixture, StableHLO_v1.25.3) | 6 | same | 15 / 28 / 11 | 8 | 4 VHLO tensors | 465 / 0 / 45 of 510 (91.2%) |
| `squeezenet` | 1 | 1,3,2,4,6,5,0 | 130 / 342 / 55 | 126 | 52 dense + 8 array, 4995924 B | 5001310 of 5001310 (100%) |
| `model` | 6 | 1,3,2,4,6,5,0,8 | 735 / 20234 / 117 | 18125 | 683 external parameters (missing) | 409706 / 0 / 8305 of 418011 (98.0%) |
| `resnet50` | 6 | same | 688 / 7201 / 99 | 3921 | 6 dense/array | 141711 / 0 / 6748 of 148459 (95.5%) |

Opaque bytes are op property payloads (v≥5) and non-builtin dialect attr/type entries; every opaque region has its offset and length.

Walker facts used before the implementation:

| Sample | Version | Sections (id order) | Strings / attrs / types | Ops | Tensors (inline dense / resource) | Coverage target |
| --- | --- | --- | --- | --- | --- | --- |
| `empty.vd` | 6 | 1,3,2,4,6,5,0,8 | 3 / 2 / 0 | 1 | 0 / 0 | 100% structural |
| `dense.vd` | 6 | same | 10 / 15 / 6 | 7 | 3 (16 + 24 + 4 B splat) / 0 | 100% |
| `resource.vd` | 6 | same; resource aligned 16, pad 13 | 12 / 13 / 5 | 6 | 0 / 2 (data at 224 and 242) | 100% |
| `resource.v3` | 3 | no section 8; resource unpadded | 15 / 20 / 5 | 6 | 0 / 2 | 100% |
| `jax_export.vhlo` | 6 | same | 26 / 46 (18 vhlo) / 12 (10 vhlo) | 8 | 2 VHLO tensors (opaque until VHLO codes) | 100% structural; vhlo entries opaque but bounded |
| `squeezenet` | 1 | 1,3,2,4,6,5,0 | 130 / 342 / 55 | 126 | 52 dense + 8 array blobs, 4995924 B together (99.9% of the file) | 100% |
| `model` | 6 | same | 735 / 20234 / 117 | 18125 | 683 external parameters | 100% structural |
| `resnet50` | 6 | same | 688 / 7201 / 99 | 3921 | 6 small dense/array; external parameters | 100% structural |
