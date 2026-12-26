# FORMAT: gguf

Status: complete (layout)   Updated: 2026-12-22
(every byte of 7 real and 8 generated samples tiled by header, KV, tensor-info, padding and tensor regions with no gap
or trailing byte; GGUF stores no graph. The pparse parser implements this, see "pparse parser".)
Blocked: none
Producer(s): llama.cpp (`convert_hf_to_gguf.py`, `llama-quantize`, `llama-gguf-split`), ggml `gguf.cpp` writer, `gguf-py` (pip `gguf`), third-party quantizers        Extensions: .gguf (split shards `<prefix>-00001-of-0000N.gguf`)        Beads: yannt-ygr

Sibling artifacts that are *also* `.gguf`: multimodal projector sidecars (`mmproj-*.gguf`), MTP draft heads
(`mtp-*.gguf`), LoRA adapters, vocab-only files (`gguf.md` naming section, l.23-60): same container, different
metadata. `ident/extensions.py:289-302` is right on extension and magic; its link `ggerganov/ggml` now lives at
`ggml-org/ggml`.

## Sources

| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| https://raw.githubusercontent.com/ggml-org/ggml/master/docs/gguf.md (accessed 2026-12-04) | official spec | header, value types, strings/arrays, tensor info, alignment, endianness (l.147-151), version history (l.770-786), standard keys, file naming (l.23-60) | MIT. Text lags the code (alignment rule, v1 widths not stated) |
| https://raw.githubusercontent.com/ggml-org/ggml/master/src/gguf.cpp (accessed 2026-12-14) | official reference reader | limits l.20-21 (`GGUF_MAX_STRING_LENGTH`, `GGUF_MAX_ARRAY_ELEMENTS` = 1 GiB / 2^30), bounded reads l.272-343, base of alignment l.353, version checks l.475-500, header counts l.505-526, alignment type/power-of-2 l.608-619, tensor info checks l.625-765, data start l.777, tiling + overflow l.786-815 | MIT. Highest-reliability source for hostile-input rules |
| https://raw.githubusercontent.com/ggml-org/ggml/master/include/gguf.h, `include/ggml.h` (accessed 2026-12-14) | official | `GGUF_MAGIC`, `GGUF_VERSION 3`, `GGUF_DEFAULT_ALIGNMENT 32`; `enum ggml_type` up to `GGML_TYPE_F8_E4M3 = 43`, `GGML_TYPE_COUNT = 44` (ggml.h:260-263) | MIT |
| https://raw.githubusercontent.com/ggml-org/ggml/master/src/ggml-common.h, `src/ggml.c` (accessed 2026-12-14) | official | `block_*` structs with `static_assert(sizeof)`; type traits `.blck_size`/`.type_size` (e.g. Q8_1 ggml-common.h:269, ggml.c:754-760) | MIT. Source of the quant table |
| llama.cpp tag `b1100`, `ggml.c` l.19466-19760 (accessed 2026-12-14) | official, historical | the last reader with GGUF v1 compatibility ("temporary handling of GGUFv1 >> remove after Oct 2023"): exact v1 field widths | MIT |
| llama.cpp `src/llama-arch.cpp`, `src/llama.cpp`, `tools/gguf-split/gguf-split.cpp` (accessed 2026-12-04) | official | `split.no`, `split.count`, `split.tensors.count`; shard naming `%s-%05d-of-%05d.gguf` | MIT. Not in the ggml spec |
| gguf-py 0.19.0 (`pip install gguf`, `gguf/constants.py`, `gguf_writer.py`, `gguf_reader.py`) | official writer/reader (Python) | sample generation; `GGML_QUANT_SIZES` (stale for Q8_1, lacks 42-43); oracle `GGUFReader` | MIT. Lab only |
| Netron `source/gguf.js` (local checkout dd82f5d, accessed 2026-12-04) | third-party reader | independent reader; quant table to id 41; versions >= 2 only for tensors | MIT. Not re-read in Phase B |
| Hugging Face `ggml-org/models-moved`, `tinyllamas/` (accessed 2026-12-14) | samples | real LE, BE, Q4_0 and split Q8_0 files | see Samples |

## Versions

| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| 1 | llama.cpp Aug 2023 | `tensor_count`, `metadata_kv_count`, every string length, array element count and tensor `dims[i]` are **u32**; `n_dims`, value types, `ggml_type` are u32 and the tensor `offset` is **u64** as in later versions (llama.cpp b1100 `ggml.c`: `gguf_fread_str_v1` l.19521, header l.19590-19602, array count l.19650-19656, dims l.19716-19722, `struct gguf_tensor_info` l.19473-19481) | none. Current ggml rejects v1 (`gguf.cpp:493-495`) |
| 2 | llama.cpp Aug 2023 - | those fields become u64 (gguf.md l.778-783) | none (generated v2 is byte-identical to v3 LE apart from the version) |
| 3 | current (`GGUF_VERSION 3`) | big-endian files allowed (gguf.md l.774-776); layout unchanged | all samples below |

Endianness is not a header field. ggml reads `version` LE and, when its low 16 bits are zero, reports "other
endianness" (`gguf.cpp:482-491`). The parser uses the same test to choose `>` for **every** field, including
tensor data (E3, below). Versions 0 and > 3 are rejected by ggml.

## Samples

| File | sha256 | Size | Version | Source | License | Produced by |
| --- | --- | --- | --- | --- | --- | --- |
| stories260K.gguf | 270cba1bd5109f42d03350f60406024560464db173c0e387d91f0426d3bd256d | 1,185,376 | 3 LE, 48 tensors F32, 19 KV | HF `ggml-org/models-moved/tinyllamas/` | not stated (llama2.c tinyllamas, MIT upstream; unconfirmed) | llama.cpp converter |
| stories260K-be.gguf | 276d6f9d9050e79670a113492331dc52b3568690b03f5e633521cbed020bfc1c | 1,185,376 | 3 **BE** | same | same | same |
| stories260K-infill.gguf | 102f2a00a5bfc56d0706467830bda9e39fa5d7df1cd55e47291dd25b4b509140 | 1,185,760 | 3 LE, 28 KV | same | same | same |
| stories15M-q4_0.gguf | 66967fbece6dbe97886593fdbb73589584927e29119ec31f08090732d1861739 | 19,077,344 | 3 LE, 57 tensors, types F32/Q4_0/Q8_0 | same | same | `llama-quantize` |
| stories15M-q8_0-0000{1,2,3}-of-00003.gguf | 8a3a7404...4e4040, 4a70d35f...ffb355, b2d72a33...14bc | 10,517,152 / 10,381,216 / 5,773,312 | 3 LE, 2+7+48 tensors | same, `split/` | same | `llama-gguf-split` |
| `tests/labs/gguf/samples/*.gguf` (8 files, 192 B - 6.8 KiB) | in git | - | 3 | `tests/labs/gguf/gguf_gen.py` | MIT (ours) | gguf-py 0.19.0: plain (13 KV types + nested array), align64, bigendian, allquant (34 types), split x3, notensors |

Real samples are not in git (1-19 MB each); the generated ones are.

## Schema and family

- Schema: none; the format is hand-specified (gguf.md), ggml `gguf.cpp` is the executable spec. Ship only constant
  tables (value types, ggml_type).
- Netron reader: yes (`source/gguf.js`).
- Family: **Magic + KV metadata + tensor-info table + aligned data**. Template for the resumable record loop:
  `lazy/safetensors` / `lazy/om` partition table; `lazy/gguf` only as a layout reference.

## Identification

- Magic: `47 47 55 46` (`GGUF`) at 0 in LE **and** BE files (the magic is compared as bytes, E3 on 15 files).
- Cheap checks within the head: `u32 version` at 4; LE value in {1,2,3}, or low 16 bits zero and the byte-swapped
  value in {2,3} (BE, v1 had no BE). For v>=2: `u64 tensor_count` at 8, `u64 metadata_kv_count` at 16, then the first
  KV key length (<= 65535, spec) and type (< 13). The tensor-info table is usually far beyond the head (stories260K:
  infos start at 11,347; real LLM tokenizers are MiBs), so the probe cannot check structure beyond the first KV.
- Tail: no footer; the last bytes are tensor data or zero padding (E4, every sample ends exactly at `data_end`).
- Distinguish from: legacy `ggml`/`ggmf`/`ggjt` llama.cpp files (other magics), safetensors, anything else (the
  4-byte ASCII magic plus a version in 1..3 is already decisive).
- Probe: `Rank.STRUCTURE` when magic + valid version (+ plausible counts when v>=2); `Rank.MAGIC` for magic with an
  unknown version; reason `"magic GGUF v3"` / `"magic GGUF v3 big-endian"`. Weak signals: `.gguf`, shard-name regex
  `-(\d{5})-of-(\d{5})\.gguf$`.

## File map

Every byte, in order (E4 for the whole map: the regions tile all 15 samples, `trailing = 0`).

| Offset | Length | Name | Type/Encoding | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| 0 | 4 | magic | `GGUF` | E3 | yes |
| 4 | 4 | version | u32 (endianness test above) | E3 | yes |
| 8 | 8 (4 in v1) | tensor_count | u64 | E3: equals tensor-info records found, 15 files | yes |
| 16 (12) | 8 (4) | metadata_kv_count | u64 | E3: equals KVs found | yes |
| 24 (16) | n | metadata KVs | key string, u32 value_type, value | E4 (records tile up to the infos) | yes |
| after KVs | n | tensor infos | name string, u32 n_dims, dims[n_dims], u32 ggml_type, u64 offset | E4 | yes |
| after infos | 0..A-1 | padding | zero bytes to the next multiple of A from the **GGUF start** | E3: all zero in 15 files | region (padding) |
| data_start | Σ pad(nbytes_i, A) | tensor data | tensor i at `data_start + offset_i`; `offset_i` equals the running padded sum (dense, in info order) | E4: 15 files | regions + UNLOADED data nodes |
| between tensors | pad(nbytes)-nbytes | padding | zero bytes | E3 (exception: gguf-py Q8_1, see Inferences) | region (padding) |
| data_end | size - data_end | trailing | none seen (0 in 15 files) | E4 | region (opaque, `trailing`; view) |

`A` = `general.alignment` (u32, default 32). Zero-tensor files: ggml does not pad after the infos when
`n_tensors == 0` (`gguf.cpp:777`), but gguf-py does (notensors.gguf: 12 zero bytes after the last KV, file ends at
the aligned offset). Both are valid; name the bytes `padding` when they are zero and shorter than A.

## Structures

- **string**: u64 length (u32 in v1) + bytes, no NUL. Not validated as UTF-8 by ggml. ggml limit: 1 GiB and
  `<= bytes remaining` (`gguf.cpp:330-343`).
- **KV**: key string + `u32 value_type` + value. Value types 0 u8, 1 i8, 2 u16, 3 i16, 4 u32, 5 i32, 6 f32,
  7 bool (1 byte), 8 string, 9 array, 10 u64, 11 i64, 12 f64 (E3: all 13 written by gguf-py and decoded by the walker,
  plain.gguf). Duplicate keys rejected by ggml (`gguf.cpp:561`).
- **array**: `u32 elem_type`, `u64 count` (u32 in v1), then `count` elements; elements may be strings or **arrays**
  (nesting: each inner array has its own elem_type + count, E3 on `t.arr_nested = [[1,2],[3]]`, plain.gguf
  offset 460, 72 bytes: `09000000 | 02.. | 05000000 02.. 01000000 02000000 | 05000000 01.. 03000000`). ggml: count
  <= 2^30 and `count x elem_size <= bytes remaining` (`gguf.cpp:280-295`). Large scalar arrays (token scores,
  types: 512 x f32/i32 in stories260K, 100k+ in LLMs) are length-known and can stay unloaded; string arrays are not.
- **tensor info**: name string (< 64 bytes, no duplicates), `u32 n_dims` (<= 4), `dims[n_dims]` u64 (u32 v1),
  `u32 ggml_type` (< 44 today), `u64 offset` (multiple of A). `dims[0]` is the contiguous axis (ggml `ne[0]`); the
  NumPy shape is `dims` reversed (E3: GGUFReader `t.shape` == dims, `token_embd.weight` dims `[64, 512]` = 512 rows of
  64). ggml requires `dims[0] % block_elems == 0` (`gguf.cpp:738`; true in all 15 files).
- **nbytes** = `prod(dims) / block_elems * block_bytes` (E5 vs GGUFReader `n_bytes` on 9 files; E4 by tiling).

## Tensors

- Metadata in the info table; data in the same file at `data_start + offset` (split models: each shard holds only
  its own tensors, see Companion files).
- Data of a BE file is byte-swapped per element (E3: `stories260K-be` tensor region == LE region with every f32
  swapped; raw bytes differ). A view must use `>` dtypes for BE files; quantized blocks in BE files were not
  sampled (open question).
- ggml_type table (all sizes from `ggml-common.h` static_asserts; E5 against GGUFReader for every id gguf-py knows
  except Q8_1, E4 by tiling for F32/Q4_0/Q8_0 on real files):

| id | name | elems/block | bytes/block | `meta.py` (before the rewrite) |
| --- | --- | --- | --- | --- |
| 0 | F32 | 1 | 4 | ok |
| 1 | F16 | 1 | 2 | ok |
| 2 | Q4_0 | 32 | 18 | ok |
| 3 | Q4_1 | 32 | 20 | ok |
| 6 | Q5_0 | 32 | 22 | ok |
| 7 | Q5_1 | 32 | 24 | ok |
| 8 | Q8_0 | 32 | 34 | ok |
| 9 | Q8_1 | 32 | 36 | ok (gguf-py says 40: stale) |
| 10 | Q2_K | 256 | 84 | ok |
| 11 | Q3_K | 256 | 110 | ok |
| 12 | Q4_K | 256 | 144 | ok |
| 13 | Q5_K | 256 | 176 | ok |
| 14 | Q6_K | 256 | 210 | ok |
| 15 | Q8_K | 256 | 292 | ok |
| 16 | IQ2_XXS | 256 | 66 | ok |
| 17 | IQ2_XS | 256 | 74 | ok |
| 18 | IQ3_XXS | 256 | 98 | ok |
| 19 | IQ1_S | 256 | 50 | **wrong (58)** |
| 20 | IQ4_NL | 32 | 18 | ok |
| 21 | IQ3_S | 256 | 110 | **wrong (106)** |
| 22 | IQ2_S | 256 | 82 | ok |
| 23 | IQ4_XS | 256 | 136 | ok |
| 24-27 | I8 I16 I32 I64 | 1 | 1 2 4 8 | ok |
| 28 | F64 | 1 | 8 | ok |
| 29 | IQ1_M | 256 | 56 | ok |
| 30 | BF16 | 1 | 2 | ok |
| 34 | TQ1_0 | 256 | 54 | ok |
| 35 | TQ2_0 | 256 | 66 | ok |
| 39 | MXFP4 | 32 | 17 | **missing** |
| 40 | NVFP4 | 64 | 36 | **missing** |
| 41 | Q1_0 | 128 | 18 | **missing** |
| 42 | Q2_0 | 64 | 18 | **missing** (not in gguf-py) |
| 43 | F8_E4M3 | 1 | 1 | **missing** (not in gguf-py) |

Removed ids 4, 5, 31-33, 36-38 and any id >= 44: unknown size; keep the tensor metadata, `nbytes = None`, and stop
deriving later regions from tiling (the data section becomes one opaque region from the first unknown tensor).
Dtype registry names: use the ggml names (`Q4_K`, `IQ2_XS`, ...); plain types map to `F32 F16 BF16 F64 I8 I16 I32
I64 F8_E4M3`. Dequantisation is out of scope.

## Graph

None stored. `general.architecture` plus `<arch>.*` hyper-parameters and tensor names (`blk.N.attn_q.weight`) are
all there is; the runtime hard-codes the graph. pparse: no Graph view for GGUF.

## Provenance metadata

KVs (gguf.md): `general.name`, `.author`, `.version`, `.organization`, `.finetune`, `.basename`, `.description`,
`.quantized_by`, `.size_label`, `.license*`, `.url`, `.doi`, `.uuid`, `.repo_url`, `.tags`, `.languages`, `.datasets`,
`.file_type`, `general.source.*`, `general.base_model.*`; structural: `general.architecture`,
`general.quantization_version`, `general.alignment`. Observed in samples: only `general.architecture`, `general.name`,
`general.file_type`, `general.quantization_version` (no producer/tool key in any sample).

## Companion files and dependencies

- **Split models** (E3 on the real stories15M-q8_0 set and the generated set): shard k (1-based in the name, `split.no
  = k-1`) is a complete GGUF. Shard 1 has all model KVs plus `split.no` (u16, type 2), `split.count` (u16) and
  `split.tensors.count` (i32, type 5); shards 2..N have **only** those three KVs (n_kv = 3, so no
  `general.alignment`: default 32). Σ shard tensor counts == `split.tensors.count` (2+7+48 = 57). Shards share no
  offsets; each tiles by itself.
- Sidecars (`mmproj-*`, `mtp-*`, LoRA, vocab-only): linked by name/metadata only.
- No container needed; GGUF inside tar/zip/HF cache is handled by `source_window`.

## Schemas

None to ship.

## pparse parser

`lazy/gguf/{__init__,meta,state}.py`, `view/gguf.py` (`Gguf`, `GgufTensor`), `cli/pparse_gguf.py` (`pparse gguf view`),
tests `tests/unit/test_gguf_parser.py` + `fixtures_gguf.py`. The first version (a crash on every real file, not resumable,
no hostile-input checks, two wrong quant sizes, no big-endian) was rewritten; the nine gaps listed in the earlier
revision of this document are closed except as noted below.

- States: `GgufParsingHeader` -> `GgufParsingKv` (one KV per step) -> `GgufParsingTensorInfo` (one info per step) ->
  `GgufParsingLayout` (no reads) -> complete. Arrays that are not small scalar arrays are queued required children
  (`GgufParsingArray`; strings batched up to 512 per step, nested arrays one child each, no recursion). Tensor data and
  big scalar arrays are UNLOADED `GgufParsingBlob` nodes.
- Value layout: see the docstring of `lazy/gguf/__init__.py`. Offsets in values are relative to the GGUF start.
  `regions` use the interim shape (kind, name, offset, length, evidence + `fill`/`alignment`/`verified` for padding);
  size-dependent parts (`trailing`, a zero-tensor pad, `length: None` of an untiled tail, coverage) are computed in the view
  so that a resumed parse equals an uninterrupted one.
- Limits: `MAX_STRING` 1 GiB, `MAX_ARRAY` 2^30, key/name read bound 65535, `MAX_DIMS` 4 (`meta.py`); scalar arrays up to
  64 KiB are read inline. Impossible values (bad magic/version, count or length past the extraction, unknown value or
  array element type, `n_dims` > 4) raise `UnsupportedFormatException` and keep the tree built so far.
- Deviations from the plan of record (also in the Beads notes): minimum v1 tensor info is 20 bytes, not 16 (probe only).
- Split models: the scanner groups `<base>-0000N-of-0000M.gguf` on shard 1 (`STRUCTURE` for a full set, `MAGIC` with holes; no
  group without shard 1). The other shards are parsed under the root as `shards: {number: Node}`, so none is hidden by the claim.
  `Gguf.shards()` gives a view per shard (group members or files beside the opened one); `Gguf.split_status()` lists missing
  shards and compares the tensor count with `split.tensors.count` (57 of 57 on the real stories15M-q8_0 set).
- CLI: `pparse gguf view|tensors|kv PATH`; `tensors --all-shards` covers a split model.
- Tensor data and big-array blob nodes are positioned with `data.open(abs_offset)`; `Range.seek` clamps to the end of a
  truncated file and would mis-position them on resume.
- Counts: `tensor_count` / `metadata_count` above 2^32 raise `UnsupportedFormatException`. No node or list is sized from a
  count (records are read one per step), so a count the file cannot hold ends in `EndOfDataException` at the first missing
  record, exactly like a truncated file; the probe still ranks such a header `MAGIC` (counts exceed the size). An earlier
  version rejected `count x minimum record > bytes left` in the parser; that also rejected legitimately truncated files, which
  the resume tests (`test_xml_parsers.py`) cut at every few bytes.

## Inferences

| Claim | Evidence | Counter-evidence checked |
| --- | --- | --- |
| Whole file = header + KVs + infos + zero pad to A + densely tiled padded tensors, nothing after | E4: 15 files (7 real incl. BE, Q4_0, 3 split shards; 8 generated incl. A=64, 0 tensors) tile exactly, trailing 0 | gguf-py Q8_1: tiling holds but the gap after the ggml-sized block is non-zero (gguf-py writes 40-byte blocks, 2 rows x 4 bytes extra) |
| `tensor_count`, `metadata_kv_count` equal the records present | E3: 15 files | - |
| Tensor offsets/sizes match an independent reader | E5: GGUFReader name/data_offset/n_bytes equal on 9 files | GGUFReader 0.19.0 fails on stories260K* (KeyError Duplicate GGUF.version); tiling covers those |
| BE files swap every field and every tensor element, magic stays `GGUF` | E3: stories260K-be vs stories260K: header/KV/infos decode with `>`, data equals element-swapped LE, same tiling | quantized BE not sampled |
| v1 widths (u32 counts/lengths/dims, u64 offset) | source only (llama.cpp b1100 reader) | no v1 sample exists locally or found; treat as E2 and parse, flagged |
| Alignment base is the GGUF start | `gguf.cpp:353`; all samples start at 0 so not tested on bytes | embedded case unverified |
| Q8_1 block is 36 bytes | ggml static_assert + type traits (current) | gguf-py `GGML_QUANT_SIZES` = 40; follow ggml |
| split.* types and placement | E3: real and generated sets | - |

## Open questions / next session

- A real v1 file (2023 llama.cpp output) to confirm the b1100 widths on bytes; v2 sample from a real producer.
- Quantized tensors in a BE file (are blocks swapped per field? ggml swaps per type: not checked).
- Non-zero gaps in the wild (only gguf-py Q8_1 produces them): flag, do not fail.
- Embedded GGUF (inside tar) to test the alignment base.
- gguf-py `GGUFReader` duplicate-field failure on stories260K: upstream bug, not ours; not investigated.

## Test vectors

| Sample | version/endian | KV | tensors | kv_end (infos start) | infos_end | data_start | data_size | coverage |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| stories260K.gguf | 3 LE | 19 | 48 (F32) | 11,347 | 14,152 | 14,176 | 1,171,200 | 100 % (24 B pre-data pad) |
| stories260K-be.gguf | 3 BE | 19 | 48 | 11,347 | 14,152 | 14,176 | 1,171,200 | 100 % |
| stories15M-q4_0.gguf | 3 LE | 20 | 57 (F32, Q4_0, Q8_0) | - | - | 727,136 | 18,350,208 | 100 % |
| stories15M-q8_0-00002-of-00003 | 3 LE | 3 | 7 | - | - | 544 | 10,380,672 | 100 % |
| labs plain.gguf | 3 LE | 17 | 3 (F32 [3,2], F16 [5], I32 [4]) | - | - | 640 | 96 | 100 % |
| labs align64.gguf | 3 LE, A=64 | 2 | 2 | - | - | 192 | 384 | 100 % |
| labs notensors.gguf | 3 LE | 17 | 0 | 532 | 532 | 544 | 0 | 100 % (12 B pad) |

First tensors of stories260K: `token_embd.weight` dims [64, 512] F32 offset 0 nbytes 131,072;
`output_norm.weight` [64] offset 131,072 nbytes 256; `output.weight` [64, 512] offset 131,328.
