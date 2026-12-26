# FORMAT: safetensors

- Status: complete
- Updated: 2026-12-14
- Blocked: none
- Producers: Safetensors Rust/Python, Transformers, Hugging Face Hub exporters
- Extensions: `.safetensors`, `*.safetensors.index.json`, `*.safetensors.index.<variant>.json`
- Beads: `yannt-nln` (TASK-79)

## Sources

| Source | Kind and license | Covers |
| --- | --- | --- |
| [Safetensors Format section](https://github.com/safetensors/safetensors#format) (accessed 2026-12-14) | Official, Apache-2.0 | Binary envelope, JSON header, writer conventions, contiguous payload. |
| [Rust reader 0.7.0](https://github.com/safetensors/safetensors/blob/v0.7.0/safetensors/src/tensor.rs), [0.8.0](https://github.com/safetensors/safetensors/blob/v0.8.0/safetensors/src/tensor.rs), and [main](https://github.com/safetensors/safetensors/blob/main/safetensors/src/tensor.rs) (accessed 2026-12-14) | Official, Apache-2.0 | `read_metadata`, `Metadata::validate`, `Dtype::bitsize`, duplicate-key handling on main. |
| [Header JSON Schema on main](https://github.com/safetensors/safetensors/blob/main/docs/safetensors.schema.json) (accessed 2026-12-14) | Official repository, Apache-2.0 | Header fields and types. Its constraints differ from the reader. |
| [Safetensors releases](https://github.com/safetensors/safetensors/releases) and [0.6.2 dtype enum](https://github.com/safetensors/safetensors/blob/v0.6.2/safetensors/src/tensor.rs) (accessed 2026-12-14) | Official, Apache-2.0 | Dtype additions and reader changes. |
| [Netron reader](https://github.com/lutzroeder/netron/blob/main/source/safetensors.js) (accessed 2026-12-14) | Independent viewer, MIT | Binary probe, shard index recognition, tensor-name grouping and dtype mappings. |
| [FORMAT-transformers.md](FORMAT-transformers.md), [FORMAT-flax.md](FORMAT-flax.md) | Repository docs | Shard naming, loader precedence and Flax metadata. |

## Versions

There is no on-disk version field. Dtypes and validation have evolved across
library releases.

| Library version | Format or reader changes | Evidence |
| --- | --- | --- |
| 0.6.x | F4 and F6 support was announced for the 0.6 line. F8_E8M0 is present by 0.6.2. | Release notes and the tagged 0.6.2 enum. |
| 0.7.0 | Adds C64. Accepts 20 of the dtype names below. Accepts leading JSON whitespace, despite the README's first-byte rule. | Tagged source and local oracle. |
| 0.8.0 | Adds the two FNUZ FP8 names. The release source explicitly accepts leading JSON whitespace. | Tagged source and release notes. |
| main | `UniqueMap` rejects duplicate tensor names and duplicate entries in `__metadata__`; 0.7.0 accepted both in the vectors below. | Upstream source and 0.7.0 oracle. |

## Samples

Paths are relative to the YanNT workspace unless noted.

| File | SHA-256 | Size | Source, producer and license |
| --- | --- | ---: | --- |
| `tiny.safetensors` | `a6f99a107a385ac36001d01d3699770a32fe9454a3c4406d5d7d572e52b34948` | 220 B | Generated for this investigation with Safetensors 0.7.0. Recipe below. |
| `../yannt-dirty/packages/thirdparty_pparse/tests/data/models/yolo/yolov5su.safetensors` | `94c04eba8af3c6f631b6616ed31ea94098ca80d70538e9f9523d6ba406e0c221` | 18,388,928 B | Local conversion from Ultralytics weights. Converter and sample license unverified. Same hash as the Phase A sample. |
| `imports/models/bert/safetensors_sharded/model.safetensors.index.json` | `71c251a59a98d1ae4c86eb51947cf0dd1b6644bc0f2c48021ebeb858bac9b01b` | 16,966 B | Local BERT import with five F32 shards. Export command and sample license unverified. |

The [tiny random sharded BERT repository](https://huggingface.co/hf-internal-testing/tiny-random-bert-sharded/tree/04a52fc6ff50bf21639d65be441bd2bd8410ef5d)
is a separate public sample described in [FORMAT-transformers.md](FORMAT-transformers.md).

## Schema and family

- Family is length-prefixed JSON header plus raw data. The existing parser is
  `lazy/safetensors`, with the companion set under `lazy/safetensors/index`.
- Netron has a reader in `source/safetensors.js`.
- The upstream draft 2020-12 schema covers the decoded header. Its dtype pattern
  excludes several verified dtype names, its tensor objects forbid extra fields
  accepted by the reference reader, and it cannot express file extent or
  duplicate-key validation after JSON materialization.

## Identification

- The first eight bytes are an unsigned little-endian length `N`. There is no
  fixed magic or trailer. Valid JSON needs at least two bytes and the reference
  caps `N` at 100,000,000 bytes. When the extraction size is known,
  `8 + N <= size` must hold for a complete header.
- A normal writer puts `{` at byte 8. Readers can accept bounded leading JSON
  whitespace. With the full header in the probe window, check its object shape,
  descriptor fields and available size arithmetic before giving structural rank.
  A prefix with plausible length and tensor or metadata fields is evidence for a
  large or partial header. The `.safetensors` extension supplies a weak match.
- A generic length-prefixed JSON object also passes pparse's current probe.
  GGUF, NPY, ZIP, and Git LFS pointers lack the Safetensors structure.
- An index is a JSON object with a nonempty `weight_map` mapping tensor names to
  `.safetensors` filenames. A complete map with typed values supplies stronger
  evidence than a substring. Canonical and variant suffixes supply weak
  evidence when the map is outside the probe window. A `.bin` map belongs to
  the PyTorch checkpoint convention.

## File map

All offsets below are relative to the start of the extraction. Ranges are
half-open. The examples tile the complete files (E4 for extents).

| Offset | Length | Name | Encoding | Tiny length | YOLO length |
| ---: | ---: | --- | --- | ---: | ---: |
| 0 | 8 | Header length `N` | u64 little-endian | 8 | 8 |
| 8 | `N - P` | Header object | UTF-8 JSON | 194 | 39,439 |
| `8 + N - P` | `P` | Writer padding | ASCII spaces in these samples | 6 | 1 |
| `8 + N` | Final `end` | Tensor data | Little-endian, C order | 12 | 18,349,480 |

The writer rounds the header length to a multiple of eight with spaces. A
reader can accept an unaligned data start and other trailing JSON whitespace.
The JSON header has a declared byte window even if its object ends early.
The pparse tree exposes the length, a bounded JSON header node, and lazy
tensor data nodes. The header decoder checks UTF-8, JSON structure and decoded
key uniqueness within that window. It accepts JSON whitespace and records
trailing whitespace as padding. Root `diagnostics` and `regions` describe
unavailable or unvalidated payload bytes. `coverage` reports known, padding,
opaque and total bytes. The total stays unknown for a pending extraction whose
end is unavailable without reading the payload.

## Structures

| Scope | Field | Representation and validation |
| --- | --- | --- |
| Binary prefix | `header_length` | Eight bytes at offset 0. Reject a length above 100,000,000 before reading the header. |
| Header object | Tensor name | A JSON object key identifying a tensor descriptor. Duplicate names violate the published format. |
| Header object | `__metadata__` | Optional map from strings to strings. The 0.7.0 oracle rejected an integer value and treated a null map as absent. |
| Tensor descriptor | `dtype` | Case-sensitive wire dtype name. |
| Tensor descriptor | `shape` | Array of nonnegative integer dimensions. Empty array is rank zero and contributes one element. Any zero dimension makes the tensor empty. |
| Tensor descriptor | `data_offsets` | Exactly two nonnegative integers, `[begin, end]`. Both are relative to `8 + N`. |

Validate extents in `(begin, end)` order. This puts an empty entry
`[k, k]` before a nonempty entry starting at `k`. The first begin must
equal zero. Every subsequent begin must equal the previous end, and every
end must be at least its begin. For a complete file the last end must
equal `file_size - 8 - N`, including zero for a tensorless file. Compute
`product(shape) * element_bits` with checked arithmetic. Require a whole
number of bytes and equality with `end - begin`.

pparse retains the header and complete tensor ranges on a short payload.
Prefix, header and payload reads can resume when the input grows. In a
complete file, a gap or trailing bytes produce diagnostics and opaque
regions. Participating overlaps and invalid tensor extents are excluded
from the data-node map. An invalid length prefix or malformed JSON header
stops the parse with an error.

## Tensors

| Wire dtype | Bits per element | Notes |
| --- | ---: | --- |
| `F4` | 4 | Packed in the byte stream. Two elements per byte. |
| `F6_E2M3`, `F6_E3M2` | 6 | Four elements occupy three bytes. |
| `BOOL`, `U8`, `I8` | 8 | BOOL occupies a full byte. |
| `F8_E4M3`, `F8_E5M2`, `F8_E8M0` | 8 | Preserve the raw wire names. Netron maps F8_E4M3 to float8e4m3fn. |
| `F8_E4M3FNUZ`, `F8_E5M2FNUZ` | 8 | Verified in the 0.8.0 source. |
| `I16`, `U16`, `F16`, `BF16` | 16 | |
| `I32`, `U32`, `F32` | 32 | |
| `I64`, `U64`, `F64`, `C64` | 64 | C64 stores two 32-bit components. |

The 22 names above have authoritative bit widths (E5). The 0.7.0 oracle
accepted byte-aligned eight-element descriptors for the 20 names it supports
and rejected the two FNUZ names. These cases test layout, without interpreting
packed numeric values. Byte-aligned F4 and F6 payloads passed, while a one-element
F4 and a three-element F6 failed. The format defines no strides or quantization
parameters. Scale tensors can be named independently by the producer.

An unloaded tensor range has extraction-relative offset `8 + N + begin` and
length `end - begin`. The standalone and index views expose the wire dtype
and raw bytes for each usable range. NumPy conversion covers the byte-aligned
native types, including BOOL, F16 and C64. BF16, FP8, and packed F4/F6 use raw
bytes in the view. For unknown future dtypes, pparse retains a safe declared
span as opaque and leaves the independently computed byte count unknown.

## Graph

The file stores a flat tensor table. Dotted names are a producer convention.
Netron groups them for display. No operator, edge, input/output or subgraph
records are defined.

## Provenance metadata

`__metadata__` is a free-form string map. The local BERT shards carry
`{"format":"pt"}`, the tiny fixture carries `{"format":"lab"}`, and YOLO
has no metadata entry. A producer name, timestamp or tool version is optional
application metadata. A shard index can independently include
`metadata.total_size` and `metadata.total_parameters`.

## Companion files and dependencies

The standalone binary needs no companion. In the Transformers convention, an
index JSON maps each tensor name to a shard in the same directory. Variant
index names insert the variant before `.json`, for example
`model.safetensors.index.fp32.json`. Read each distinct named shard once and
resolve an indexed tensor using its designated shard. The index does not
supply tensor extents, dtypes or shapes. pparse validates the complete index
within the scanner claim budget before grouping a complete sibling set.
Direct parsing bounds the index JSON to 64 MiB and keeps the mapping and
metadata when a shard is missing. Entries for missing shards retain the
stored filename and report unknown dtype, shape and extent. See
[FORMAT-transformers.md](FORMAT-transformers.md) for naming and loader
precedence.

## Schemas

No schema is shipped with pparse. Use the upstream JSON schema as a field
reference and the binary layout and reader checks for validation.

## Inferences

| Claim | Evidence | Countercheck |
| --- | --- | --- |
| Tiny and YOLO have contiguous, correctly sized payloads. | E4: independently decoded every descriptor and checked the length equation and EOF. E5: Safetensors 0.7.0 matched names, dtypes, shapes and all 430 per-tensor byte hashes against raw slices. | Includes rank zero and empty tensors in the tiny file. |
| The on-disk JSON order is irrelevant to contiguity. | E5: tagged reader sorts pairs and the oracle accepted reverse key order and a zero-length tie. | Gaps, overlapping spans, reversed offsets, wrong lengths and extra or short payloads failed. |
| A reader may accept layout details beyond the README writer conventions. | E5: 0.7.0 accepted an extra tensor field, null metadata, leading space and trailing tab inside the header. | It rejected non-string metadata values, invalid UTF-8 and a header length above the cap. |
| Duplicate-key behavior differs by version. | E5: 0.7.0 accepted repeated tensor names and repeated metadata keys, while repeated `dtype` failed. Main's `UniqueMap` rejects duplicate names and metadata keys. | The published format disallows duplicate keys. Strict parser validation can follow that rule without copying 0.7.0's overwrite behavior. |
| The local BERT index agrees with all five shards. | E3: 199 names matched their designated shard and totaled 109,482,240 F32 elements. E4: each shard's extents tile its file and total payload equals index `total_size`. Safetensors 0.7.0 confirmed all names, dtypes and shapes. | Only shard headers and file lengths were checked for BERT. |
| Index identification requires a top-level map and Safetensors shard names. | E3: the pre-Phase-E probe promoted nested keys and claimed `.bin` indexes. Current regression tests confirm that those files fail Safetensors structural identification and claims. | Canonical and variant names fall back to an extension match. A large variant with a map beyond the probe window groups after a bounded complete read and remains unclaimed when the read budget is too small. |

## Open questions / next session

- The executable oracle was 0.7.0. Parser fixtures exercise both FNUZ widths
  and duplicate-key rejection against the tagged-source rules. Runtime oracle
  comparison for those newer upstream behaviors remains unverified.
- A standalone `safetensors-index.json` alias is recognized by Netron. Its
  producer convention remains unverified. Structural recognition is enough
  when the map identifies its shard type.

## Test vectors

Generate the tiny binary with the raw writer from the `safetensors==0.7.0`
wheel in an isolated lab environment.

```python
from pathlib import Path
from struct import pack

from safetensors import serialize

tensors = {
    "s": {"dtype": "int64", "shape": [], "data": pack("<q", 7)},
    "e": {"dtype": "float16", "shape": [0, 2], "data": b""},
    "v": {"dtype": "float16", "shape": [2], "data": pack("<ee", 1.5, -2)},
}
Path("tiny.safetensors").write_bytes(serialize(tensors, metadata={"format": "lab"}))
```

| Fixture | Header length | Data base | Tensor count | Payload bytes | Coverage |
| --- | ---: | ---: | ---: | ---: | ---: |
| Tiny | 200 | 208 | 3 | 12 | 100% |
| YOLO | 39,440 | 39,448 | 427 (69 I64, 358 F16) | 18,349,480 | 100% |
| BERT shard 1 | 744 | 752 | 7 | 97,711,104 | 100% |
| BERT shard 2 | 6,208 | 6,216 | 56 | 92,147,712 | 100% |
| BERT shard 3 | 5,552 | 5,560 | 50 | 94,503,936 | 100% |
| BERT shard 4 | 6,192 | 6,200 | 56 | 99,225,600 | 100% |
| BERT shard 5 | 3,296 | 3,304 | 30 | 54,340,608 | 100% |

Coverage in the table includes the prefix, JSON, padding and payload extents.
pparse measured the same coverage with zero opaque bytes in every file. Its
known-byte count excludes padding (6 bytes on the tiny fixture
and 1 byte on YOLO). Each sample encodes zero graph records. BERT's index and
shards are separate extractions. Its five payloads total 437,928,960 bytes.
The Phase E lab compared hashes through the pparse views with Safetensors
0.7.0 for all 629 tensors across the three fixtures.

Tiny offsets relative to the data base are `s [0, 8]`, `e [8, 8]` and
`v [8, 12]`. YOLO starts with `model.0.bn.num_batches_tracked` (I64, shape
`[]`, offsets `[0, 8]`, SHA-256
`7c9fa136d4413fa6173637e883b6998d32e1d675f88cddff9dcbcf331820f4b8`).
It ends with `model.9.cv2.conv.weight` (F16, shape `[512, 1024, 1, 1]`,
offsets `[17300904, 18349480]`, SHA-256
`d6607bef9bc506fca1fda34bbd47344a1c29af7db438718cc0b4d6eb405aacc7`).
For the byte-hash comparison, hash the direct slice and the bytes from
`safe_open(path, framework="numpy", device="cpu").get_tensor(name).tobytes()`
on a little-endian host.
