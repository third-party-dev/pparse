# FORMAT: flax

Status: tensors   Updated: 2026-12-22
(identified = identification confirmed on one sample's first 4 KiB (HTTP Range read, 8 KiB total fetched); structures from sources only)
Blocked: none for msgpack state-dicts (see FORMAT-msgpack.md). Orbax/TensorStore directory checkpoints need [OCDBT](FORMAT-tensorstore-ocdbt.md) (`yannt-5bv.5`) for key-value access and Zarr (`yannt-5bv.16`) for array reconstruction.
Producer(s): `flax.serialization.to_bytes` / `msgpack_serialize` (Flax 0.12.12 at repo head), `flax.training.checkpoints.save_checkpoint` (legacy), Hugging Face `transformers` `FlaxPreTrainedModel.save_pretrained` (v4.x), Orbax (`orbax-checkpoint`)        Extensions: `.msgpack` (also extensionless `checkpoint_<step>`)        Backlog: TASK-36

Resolution: "Flax" is a neural-network library on JAX, not one file format.
`ident/extensions.py:263-275` registers only `.msgpack` and says "not a
universal single file format", which is right. The file artifacts behind the
name are three different things, in order of priority for pparse:

1. **Flax msgpack state-dict** (primary, this doc's file map): a single
   MessagePack document produced by `flax.serialization.to_bytes` /
   `msgpack_serialize`. This is what `flax_model.msgpack` on Hugging Face and
   legacy `checkpoint_<step>` files contain, and it is the only thing Netron
   opens as "Flax".
2. **Hugging Face sharded Flax checkpoints**: several msgpack files plus a
   JSON index (`flax_model.msgpack.index.json`). Companion-file set around (1).
3. **Orbax / TensorStore checkpoint directories** (the modern Flax backend):
   a directory tree (`_METADATA`, `_CHECKPOINT_METADATA`, `manifest.ocdbt`,
   `d/<hex>` ...). Not a single file; no pparse container exists for it.

Not to be confused with `.jax` / `.jax_export` (FlatBuffers, `jax.export`
serialization): Netron registers those under a separate reader
(`source/view.js:7339`, `source/jax.js:9-18`). That belongs to a different
task, not this one. (`.msgpack` is also a generic MessagePack extension, so a
`.msgpack` file is not necessarily Flax.)

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| https://raw.githubusercontent.com/google/flax/main/flax/serialization.py (465 lines, accessed 2026-12-04) | official (reference implementation) | the wire format: nested ndarray encoding l.238-259, 270-275; ext type ids l.278-283; pack/unpack hooks l.286-314; chunked arrays l.319-390 (`MAX_CHUNK_SIZE = 2**30` l.324); `msgpack_serialize` l.396-415, `msgpack_restore` l.418-434 (`raw=False, strict_map_key=False`); list/dict/namedtuple state-dict mapping l.140-190 | Apache-2.0. Facts only recorded here. msgpack-python is the codec |
| https://raw.githubusercontent.com/google/flax/main/flax/training/checkpoints.py (1260 lines, 2026-12-04) | official | legacy file naming `checkpoint_<step>` (l.98-100, prefix default l.586), temp name `checkpoint_tmp` (l.576), `_gda` multiprocess-array directory postfix (l.68), placeholder string `//GDAPlaceholder:` (l.71), `commit_success.txt` (l.76), Orbax detection files (l.79-81, 126-130), legacy path `to_bytes` (l.722), DeprecationWarning toward Orbax (near l.690-700) | Apache-2.0 |
| Netron `source/flax.js` (209 lines, local checkout dd82f5d, 2026-12-04) | RE-with-evidence (third-party reader, "Experimental" l.2) | detection l.10-19; ext hook handles only code 1 (l.28-40) and throws on others; groups tensors by dotted path into "Module" nodes l.54-90, 112-134 | MIT. Netron has no schema for Flax. See Netron limits below |
| Netron `source/python.js:5252-5340` (`msgpack.unpackb` shim) | RE | JS msgpack decoder: all type bytes (fixmap/fixarray/fixstr 0x80-0xbf, nil/bool C0-C3, bin C4-C6, ext C7-C9 and D4-D8, floats CA/CB, ints CC-D3, str D9-DB, array DC/DD, map DE/DF), big-endian reads via DataView | MIT |
| https://github.com/msgpack/msgpack/blob/master/spec.md | official (spec) | type byte table, big-endian, ext = length + signed type + data. NOT fetched in this pass (cited by Flax l.239). Used via Netron's decoder instead | unconfirmed here |
| https://raw.githubusercontent.com/huggingface/transformers/v4.57.0/src/transformers/utils/__init__.py:293-294 | official | `FLAX_WEIGHTS_NAME = "flax_model.msgpack"`, `FLAX_WEIGHTS_INDEX_NAME = "flax_model.msgpack.index.json"` | Apache-2.0 |
| https://raw.githubusercontent.com/huggingface/transformers/v4.57.0/src/transformers/modeling_flax_utils.py (2026-12-04) | official | shard policy `flax_shard_checkpoint` l.85-147 (keys flattened with `sep="/"`, shard names `flax_model-%05d-of-%05d.msgpack` l.139, index `{"metadata": {"total_size"}, "weight_map"}` l.142-146); save paths l.1176-1206 (single file = `to_bytes(params)` l.1183; index JSON l.1190; shards unflattened again then `to_bytes` l.1200-1201); optional safetensors export with `metadata={"format": "flax"}` and `.`-joined keys l.1176-1179; git-lfs-pointer check l.430-440 | The same file is a 404 on `main` as of 2026-12-04 (checked with HEAD request), i.e. transformers dropped Flax after v4.57. Reason not checked |
| https://flax-linen.readthedocs.io/en/latest/guides/training_techniques/use_checkpointing.html (fetch summary, 2026-12-04) | official docs | legacy API vs Orbax, `flax_use_orbax_checkpointing` config switch, DeprecationWarning wording ("After July 30 2023 ... deprecated in favor of Orbax"); `flax.readthedocs.io` redirects to `flax-linen.readthedocs.io` | summary only |
| https://orbax.readthedocs.io/en/latest/guides/checkpoint/checkpoint_format.html (fetch summary, 2026-12-04) | official docs | Orbax step layout: `_CHECKPOINT_METADATA`, `commit_success.txt`, item dirs, PyTree item: `_METADATA` (JSON with `tree_metadata`, `use_ocdbt`, `use_zarr3`), `_sharding`, `_strings.json`, `array_metadatas/process_0`, `manifest.ocdbt`, `d/<hash>`, `ocdbt.process_N/` | summary; page does not say formats of `_sharding`, `_strings.json`, `_CHECKPOINT_METADATA`, nor any format version number |
| https://raw.githubusercontent.com/google/orbax/main/checkpoint/orbax/checkpoint/_src/metadata/checkpoint.py:30-32,181,216 and .../metadata/tree.py:60-67 | official | `_CHECKPOINT_METADATA` / `_ROOT_METADATA` (legacy `metadata`) are written with `json.dumps`; `_METADATA` keys `tree_metadata`, `key_metadata`, `value_metadata`, `use_zarr3`, `custom_metadata` | Apache-2.0 |
| https://google.github.io/tensorstore/kvstore/ocdbt/index.html (fetch summary, 2026-12-04) | official | OCDBT: `manifest.ocdbt`, data under `d/<32 hex>`; big-endian u32 magics manifest `0x0cdb3a2a`, version-tree node `0x0cdb1234`, B+tree node `0x0cdb20de`; little-endian u64 length, ULEB128 version, ULEB128 compression (0 none, 1 zstd), trailing little-endian CRC-32C | The page has the byte tables; values here are from a summary, unconfirmed on raw. TensorStore license: Apache-2.0 (repo LICENSE file) |

Netron limits (read from `flax.js`): detection is `buffer[0] == 0xDE || 0xDF || (buffer[0] & 0x80) == 0x80` (l.14), which is true for any first byte 0x80-0xFF. That is far looser than "top-level map" and also matches arrays (0x90-0x9f), many strings, negative fixints. Netron never reads Orbax directories and cannot decode ext types 2 (`native_complex`) or 3 (`npscalar`) (throws, l.36), and it does not undo the chunked-array encoding.

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| none declared in the msgpack stream (no header, no magic, no version field) | Flax: msgpack encoding unchanged in structure in the current `serialization.py`; chunking and `npscalar` ext were added at some point (history not checked) | unknown | see Samples |
| Orbax `_METADATA` has flags `use_ocdbt`, `use_zarr3` (Orbax docs); no numeric format version found | orbax-checkpoint | unknown | none |

Producer-side version = Flax 0.12.12 (`flax/version.py` at head, 2026-12-04). Whether older Flax emitted the same ndarray triple is not verified.

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| `flax_model.msgpack` of `hf-internal-testing/tiny-bert-flax-only` (not downloaded; first and last 4 KiB read via HTTP Range) | `d1f885a549870769ba8b61c96b051ed6a98b68573062f03fd806fcaa9712eeb4` (LFS oid from HF API tree listing, not recomputed) | 17,545,101 B (over the 5 MB sample cap, hence range reads only) | n/a | https://huggingface.co/hf-internal-testing/tiny-bert-flax-only/resolve/main/flax_model.msgpack (repo sha `c82d9a50...`, lastModified 2022-01-21) | repo has no license metadata in the HF API response (`cardData` null); treat as unknown | HF `transformers` Flax BERT `save_pretrained` (inferred from file name and tags) |
| local samples | - | - | - | none found under `tests/data` or `tests/labs` (`find` by `*.msgpack`, `*flax*`, `*.ocdbt`, `*orbax*`) | - | - |

A small local fixture can be produced with `flax.serialization.to_bytes` on a dict of small `numpy` arrays (Phase B; needs `flax`, `jax`, `msgpack`, CPU-only, out of tree, SKILL §5). No tiny (<5 MB) public Flax msgpack was identified in this pass; smaller candidates were not searched for beyond one `hf-internal-testing` listing.

## Schema and family
- Schema: none. The format is MessagePack (spec at msgpack.org) plus a Flax convention (3 ext ids + pytree-as-nested-map), documented only in code comments (`serialization.py:238-247`). Nothing to ship in `data/`; the convention is small enough to hard-code. Orbax `_METADATA` is JSON without a published schema; OCDBT has byte tables in the TensorStore docs.
- Netron reader: yes (`source/flax.js`, experimental, ext 1 only; `source/python.js` shim for the MessagePack decode). No schema file.
- Family (SKILL §4 catalog): `none(msgpack tagged-value stream, no header or index)`. Nearest by behavior is "Length-prefixed JSON header + raw data" (`lazy/safetensors`) but there is no header table: tensor metadata and bytes are interleaved in one self-delimiting tree. Closest structural template is the JSON parser (`lazy/json`, a nested tree parser) for the walker, plus `lazy/pytorch` for tensor views. No existing pparse msgpack parser (checked `src/thirdparty/pparse/lazy/` and `view/`; no `msgpack` string in the package other than `ident/extensions.py`).

## Identification
- Magic / signature: none. The file is a bare MessagePack value. Top level is a map for Flax state-dicts (state dict is a dict: `to_state_dict`, `serialization.py:96-110`), so first byte is a map marker 0x80-0x8f (fixmap), 0xde (map16) or 0xdf (map32) (Netron `flax.js:14` accepts these plus anything with the high bit set). E1 as a signal; sample 1 starts `0x83`.
- Cheap structural checks (<=4 KiB head): walk the MessagePack headers. Keys are str (`raw=False`, `serialization.py:431`). Find an ext leaf with type byte `0x01` (ext8/16/32 = 0xc7/c8/c9, or fixext for tiny arrays) whose payload decodes as: array(3) [array(rank) of uints, str dtype name (short str), bin]. The arithmetic that must hold: `ext_len == len(payload header) + bin_len` and `bin_len == prod(shape) * itemsize(dtype)` (a tensor-level E3 check). Unchunked tensors only; arrays over 2**30 bytes appear as maps with key `__msgpack_chunked_array__` (`serialization.py:344-353`).
- Tail check: none useful. No footer: the file ends where the last leaf ends (E1 from the sample tail: last 64 bytes are float32 bytes).
- Distinguish from: other MessagePack payloads (no discriminator beyond the ext-1 triple and `.msgpack` name); `jax.export` FlatBuffers (`.jax`); safetensors written by HF with `metadata {"format": "flax"}` (u64 length + JSON header, no msgpack: `modeling_flax_utils.py:1176-1179`); Orbax directories; git-lfs pointer files (text starting `version https://git-lfs...`, which HF code explicitly checks, l.430-440).
- Probe design: `Rank.STRUCTURE` (no magic available; `Rank.MAGIC` is not possible). Weak signals: extension `.msgpack` / `flax_model*.msgpack` / `checkpoint_<digits>`, first byte in map markers, first key is a short ASCII str. Strong: an ext-1 leaf found in the first 4 KiB whose triple passes the length arithmetic. A tiny Flax file with no arrays (hyper-parameters or an optimizer state with only scalars) has no ext-1 leaf and would stay at `EXTENSION` rank.
- Orbax directory: claim by name, existence of `_METADATA` / `_CHECKPOINT_METADATA` / `manifest.ocdbt` (`checkpoints.py:79-81,126-130` use these three to decide "is Orbax"). Scanner `Claim` family (SKILL §4 "Companion-file sets").

## File map
Fingerprint of sample 1 (`flax_model.msgpack`, first 4 KiB, offsets measured on the range read). Regions after the first tensor are not mapped in this pass (nothing proven beyond 4 KiB).

| Offset | Length | Name | Type/Encoding | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| 0 | 1 | root map header | `0x83` fixmap, 3 entries (embeddings, ...) | E1 (marker + key fits; the 3 keys not all read) | no |
| 1 | 11 | key `embeddings` | `0xaa` fixstr(10) | E1 | no |
| 12 | 1 | map header | `0x84` fixmap, 4 entries | E1 | no |
| 13 | 16 | key `word_embeddings` | `0xaf` fixstr(15) | E1 | no |
| 29 | 1 | map header | `0x81` fixmap, 1 entry | E1 | no |
| 30 | 10 | key `embedding` | `0xa9` fixstr(9) | E1 | no |
| 40 | 6 | ext header | `0xc9` ext32, len BE u32 `0x00ee7414` = 15,627,284, type `0x01` (ndarray) | E3 | no |
| 46 | 20 | ndarray triple header | `93 92 cd773a cc80 a7 "float32" c6 00ee7400`: array(3), shape array(2) [30522, 128], dtype `float32`, bin32 len 15,627,264 | E3 | no |
| 66 | 15,627,264 | tensor bytes | raw little-endian float32, row-major, **offset 66 is not 4-aligned** | E3 | no |
| ... | | | | | |

E3 reason: `30522 * 128 * 4 = 15,627,264 = 0x00ee7400`, and `ext_len - bin_len = 20 = ` size of the triple's header bytes (1+1+3+2+8+5). The shape/dtype shown match the vocab-size 30522 and hidden size 128 pattern of a tiny BERT (E1).

## Structures
Everything from sources, unconfirmed on bytes except where the fingerprint says so.

- Top level: one MessagePack value, a map with str keys (nested maps = pytree). `to_state_dict` maps list/tuple to a dict keyed by `"0"`, `"1"`, ... (`serialization.py:140-141`), dict keys are `str(key)` (l.158-165), namedtuples become dicts (l.183-186). Restore uses `strict_map_key=False` (l.431-433), so int-keyed maps may appear in third-party files.
- ndarray leaf: ext type 1; payload is itself MessagePack: `(shape tuple, dtype.name str, raw C-order bytes)`, packed with `use_bin_type=True` (`serialization.py:249-259`, 270-275). Bytes are `arr.tobytes('C')`, i.e. native byte order of the writer (little-endian on every common host; no byte-order marker in the file; Netron assumes `<`, `flax.js:33`). Object/structured dtypes are refused at write time (l.253-256).
- ext type 2 `native_complex`: payload = `msgpack.packb((real, imag))` (l.298-300, 308-310).
- ext type 3 `npscalar`: payload = same triple as ext 1 for a 0-d array, restored with `ar[()]` (l.294-296, 311-313).
- Chunked arrays (leaf > `MAX_CHUNK_SIZE` = 2**30 bytes, l.324, 364-376): map `{"__msgpack_chunked_array__": True, "shape": {"0": d0, ...}, "chunks": {"0": ndarray, ...}}` where each chunk is a flat ndarray leaf (l.344-353); readers concatenate chunks and reshape (l.356-362).
- Extent: every element is self-delimiting (MessagePack length prefixes are big-endian, `python.js:5262-5340`), so the whole file has no index and must be walked sequentially from byte 0. An ext/bin payload can be skipped by its length prefix without reading it, so tensor data can stay on disk.
- Hostile input: nested lengths (ext_len, inner bin_len, shape product) must all be checked against the remaining stream; the triple's internal bin length can disagree with the outer ext length. Depth is unbounded in the format. Counts of map/array entries are untrusted (map32 can claim 4 G entries).

## Tensors
- Metadata: inside each ndarray ext payload: `shape` (array of uints, `()` for 0-d), `dtype name` (numpy `dtype.name`, e.g. `float32`; `bfloat16` is special-cased on read by JAX, `serialization.py:262-267`; raw `str` of bytes there because of `raw=True` at l.272). Tensor name = path of the map keys from the root (Flax has no per-leaf name field). Netron joins path parts with `.` and groups leaves under the parent path as a "Module" node (`flax.js:60-66`); HF flat index uses `/` (`modeling_flax_utils.py:114,141`); safetensors export uses `.` (l.1177).
- Data: in this file, inside the ext payload, as a bin8/16/32 value (`use_bin_type=True`). Offset = ext payload start + length of the triple header; length = bin length. Not aligned. Chunked arrays: several such bins per logical tensor.
- dtype mapping: names are numpy dtype names (`float16`, `float32`, `float64`, `bfloat16`, `int8..int64`, `uint8..uint64`, `bool`, `complex64`, `complex128` expected from numpy; only `float32` seen on a sample, `bfloat16` named in code l.264). Which ML-dtypes names (`float8_*`, `int4`) can occur is not verified (open question). Registry names (decision-2): F32, F16, BF16, F64, I8.. U8.., BOOL, C64, C128; complex and bool may be new registry entries.
- No quantization metadata in the format (quantized weights, if any, are just int8 leaves with a scale leaf elsewhere in the tree).

## Graph
Not applicable. A Flax msgpack is a parameter pytree, not a graph: no ops, no edges. Module hierarchy is only implied by key paths (e.g. `embeddings/word_embeddings/embedding`, `kernel`/`bias`/`scale` leaves under a layer path). Netron presents path prefixes as nodes with parameter tensors as inputs and no connections (`flax.js:54-90,112-134`). The Graph view (decision-3) should treat this as a tree of modules without edges. Orbax `_METADATA` `tree_metadata` carries the same tree as JSON (keys like `"('a',)"`, per the Orbax docs), also with no graph.

## Provenance metadata
None in the msgpack file (no producer string, no version, no timestamps). Flax checkpoints written by `train_state` etc. may carry `step` and optimizer state as plain leaves. Orbax: `_CHECKPOINT_METADATA` (JSON, creation timestamp etc., per docs) and `_METADATA` `custom_metadata`. HF: `config.json` beside the file (not in the file), safetensors variant has `metadata.format == "flax"`.

## Companion files and dependencies
- HF single: `config.json`, tokenizer files beside `flax_model.msgpack` (not needed to parse).
- HF sharded: `flax_model.msgpack.index.json` (`weight_map` name -> shard file, `/`-joined keys; `metadata.total_size`), shards `flax_model-00001-of-0000N.msgpack`. Each shard is a nested msgpack map again (unflattened from `/` keys; `modeling_flax_utils.py:1200-1201`). Model: claim by index file name (companion-file set) and parse shards individually.
- Legacy Flax checkpoint dir: `checkpoint_<step>` files and optionally `checkpoint_<step>_gda/` directories for multiprocess arrays (TensorStore data) with the main file holding placeholder strings `//GDAPlaceholder:<subpath>` (`checkpoints.py:68-71,174-183,296-334`).
- Orbax dir: see Resolution item 3; TensorStore OCDBT/zarr data in `d/` and `ocdbt.process_N/` (needs pparse-cont tasks below).
- Containers: `lazy/msgpack` handles Flax state-dict framing. The [verified OCDBT checkpoint](FORMAT-tensorstore-ocdbt.md#companion-files-and-logical-values) stores Zarr v2 `.zarray` JSON inline and points to separate chunks. A [CPU Orbax v3 checkpoint](FORMAT-zarr.md#file-map) also verified Zarr v3 metadata and indexed Zstandard shards under the merged OCDBT keys.

## Schemas
none (nothing shipped).

## Inferences
- Claim: sample 1 is a Flax msgpack state-dict (`to_bytes(params)` output). Evidence E3: root map -> nested maps -> ext type 1 with the exact triple `(shape, dtype name, bytes)` described by `serialization.py:249-259`, and `ext_len - bin_len == 20` header bytes and `prod(shape)*4 == bin_len` hold. Counter-evidence checked: a generic msgpack file would pass the root-map test but would not carry an ext-1 payload with a consistent inner triple. The tail 4 KiB shows only float bytes (consistent with no footer, E1).
- Claim: tensor data offsets are not aligned (offset 66 on sample 1). Evidence E3 (computed from the measured header, 66 = 46 + 20). Consequence: numpy views must use unaligned-safe `frombuffer`; no padding region exists.
- Not inferred (needs more than 8 KiB): total key set, whether other leaves use ext 2/3, whether the file is a clean concatenation of leaves to EOF, 4-byte-aligned padding (none seen).

## Open questions / next session
1. Does `flax.serialization.to_bytes` always emit maps (never arrays) at the root? `target` passes through `to_state_dict`; root `list` becomes a dict by `_list_state_dict`, so a root array would only come from `msgpack_serialize` of a raw list (Netron handles it, `flax.js:83-86`). Not verified on bytes.
2. Which dtype names occur in practice (bf16/ML-dtypes, int4, float8, bool, complex, string arrays rejected?). Check `_dtype_from_name` (l.262-267) vs files from newer JAX.
3. Whether the Flax encoding changed over time (npscalar ext, chunking); find an old (2020-2021) public file. The 2022 HF sample matches current code.
4. The [Zarr lab](FORMAT-zarr.md#samples) generated and verified the arrays in a tiny Orbax v3 checkpoint. The checkpoint reader still needs byte maps for `_sharding`, `_strings.json`, `array_metadatas/process_*`, `_CHECKPOINT_METADATA`, and the PyTree metadata.
5. Orbax `checkpoint` file (ORBAX_CKPT_FILENAME, `checkpoints.py:79`) vs `_METADATA`: which Flax-level checkpoints produce which; how they relate to the `PyTreeCheckpointer` directory layout.
6. `.msgpack` collision: other tools use `.msgpack` for generic MessagePack. Need a discriminator in `probe` (ext-1 triple) and a policy for tiny files without arrays.
7. Hugging Face dropped Flax from transformers `main`; effect on `flax_model.msgpack` prevalence not checked (files remain on the Hub).

## Test vectors
Sample 1 (partial, first 4 KiB only): root map of 3 entries; first tensor `embeddings/word_embeddings/embedding` float32 [30522, 128], ext header at offset 40, data at offset 66, length 15,627,264. Tensor count, coverage % and last-byte location not measured (file not downloaded; total size 17,545,101 B per HF API).

Priority note: Phase A: status=identified schema=none netron=yes samples=public blockers=container:msgpack family=none(msgpack tagged-value stream) effort=M

## Implementation (2026-12-22)

Code: `lazy/flax`, `view/flax.py`; CLI `pparse flax view <state.msgpack | index.json | orbax-dir>`.
Oracle: flax 0.12.12 / orbax-checkpoint (`tests/labs/flax/make_samples.py` -> `tests/data/flax/`).

- ext 1/3 ndarray and numpy scalar, ext 2 complex, chunked arrays joined into one tensor; only the triple header is
  read, payloads stay on disk. Shape x item size is checked against the stored byte count.
- Sharded `flax_model.msgpack.index.json`: tensors come from the sibling shards (tested with a hand-written index,
  no real sharded export).
- Orbax: `_METADATA` PyTree keys matched to the arrays of the OCDBT/Zarr store (`view/zarr`), shapes cross-checked.
- Shared fix: `view/zarr_array.py` now accepts `"dtype": "bfloat16"` in Zarr v2 metadata, which Orbax writes.

Not covered: `use_zarr3=True` checkpoints (the Zarr reader handles v3, no Flax test), multi-host checkpoints,
legacy non-OCDBT Orbax layouts.
