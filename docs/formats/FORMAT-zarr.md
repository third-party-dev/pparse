# FORMAT: Zarr

Status: tensors | Updated: 2026-12-13

Blocked: none for the verified directory and OCDBT layouts. Zstandard decoding requires the optional standard-library codec.

Producers verified: TensorStore 0.1.84, Zarr-Python 3.4.2 and Orbax 0.12.13 with CPU JAX 0.12.1. Names: `.zarr` directory convention, v2 `.zarray` and `.zgroup`, v3 `zarr.json`. Beads: `yannt-5bv.16`.

## Sources

Accessed 2026-12-13.

| Source | Kind | Coverage and license |
| --- | --- | --- |
| [Zarr v1 spec](https://zarr-specs.readthedocs.io/en/latest/v1/v1.0.html) and [v2 spec](https://zarr-specs.readthedocs.io/en/latest/v2/v2.0.html) | Official specs | Store keys, JSON metadata, dtypes and chunk encoding. The [spec repository](https://github.com/zarr-developers/zarr-specs/blob/main/LICENSE) lists CC BY 4.0. |
| [Zarr-Python 1.1.0 source](https://files.pythonhosted.org/packages/ff/7a/e51d381854ddf32d26ddbfee684cd503ee539ebf79216553783b200db62b/zarr-1.1.0.tar.gz) | Official historical producer | MIT. The lab verifies the archive hash and uses the unmodified writer with a Python compatibility alias. |
| [Zarr v3.0](https://zarr-specs.readthedocs.io/en/latest/v3/core/v3.0.html) and [v3.1 core](https://zarr-specs.readthedocs.io/en/latest/v3/core/) | Official specs | Hierarchy, metadata, extension declarations and codec pipeline. The v3 core text specifies CC BY 3.0. |
| [Regular grid](https://zarr-specs.readthedocs.io/en/latest/v3/chunk-grids/regular-grid/), [default chunk keys](https://zarr-specs.readthedocs.io/en/latest/v3/chunk-key-encodings/default/), [v2-compatible chunk keys](https://zarr-specs.readthedocs.io/en/latest/v3/chunk-key-encodings/v2/) and [indexed sharding](https://zarr-specs.readthedocs.io/en/latest/v3/codecs/sharding-indexed/), [bytes](https://zarr-specs.readthedocs.io/en/latest/v3/codecs/bytes/) and [CRC32C](https://zarr-specs.readthedocs.io/en/latest/v3/codecs/crc32c/) | Official extension specs | Coordinate encoding, shard index placement and ranges. Use the [extension registry](https://extensions.zarr.dev/) for additional specifications and field schemas. Registry documents use CC BY 3.0. |
| [Zarr-Python metadata](https://zarr.readthedocs.io/en/latest/api/zarr/metadata/), [consolidated metadata](https://zarr.readthedocs.io/en/stable/user-guide/consolidated_metadata/) and [zarr-metadata JSON Schema](https://zarr.readthedocs.io/projects/zarr-metadata/en/latest/json-schema/) | Maintainer implementation and documentation | Producer behavior, v2/v3 metadata types and generated v3 document schemas. [zarr-metadata license](https://pypi.org/project/zarr-metadata/#license) is MIT. |
| [TensorStore `zarr2` driver](https://google.github.io/tensorstore/driver/zarr/index.html) and [`zarr3` driver](https://google.github.io/tensorstore/driver/zarr3/index.html) | Official producer documentation | Driver names, key-value backends, metadata fields and supported codecs. TensorStore is Apache-2.0. |
| [Orbax checkpoint format](https://orbax.readthedocs.io/en/stable/guides/checkpoint/checkpoint_format.html) and [TensorStore write-spec source](https://orbax.readthedocs.io/en/stable/_modules/orbax/checkpoint/_src/serialization/tensorstore_utils.html) | Official producer documentation and implementation | Directory and OCDBT layouts, with `use_zarr3` selecting the TensorStore driver independently of `use_ocdbt`. Orbax is Apache-2.0. |
| [Netron source tree](https://github.com/lutzroeder/netron/tree/main/source) and [reader registry](https://github.com/lutzroeder/netron/blob/main/source/view.js) | Third-party comparison | No Zarr reader, registration or bundled schema found in upstream source. Netron is MIT. |
| [Sedona fixture catalog](https://apache.googlesource.com/sedona-testing/%2B/e507cd5b594e2f2b8b4fda568b5ece478490c3dd/data/zarr/README.md) and [Viv fixture catalog](https://github.com/hms-dbmi/viv/blob/main/packages/loaders/tests/fixtures/ome-zarr/README.md) | Third-party producer evidence | Small public v2/v3 fixtures. Sedona explicitly licenses its generated data under Apache-2.0. Viv's fixture-specific redistribution terms were unverified. |

## Versions

The fixtures verify v1, v2 and major version 3. The v3.1 variants modify only metadata over producer-generated v3 payloads and test reader compatibility.

| Format version | Producer or specification | Distinguishing layout |
| --- | --- | --- |
| 1 | Zarr-Python 1.1.0 | `meta` with `zarr_format: 1`, separate `attrs`, and `compression` / `compression_opts`. Verified on the historical writer's zlib sample. |
| 2 | Zarr-Python with `zarr_format=2`, TensorStore `zarr2` (alias `zarr`) | `.zarray` or `.zgroup` holds `zarr_format: 2`. Attributes move to `.zattrs`. Array metadata names `compressor` and `filters` separately. |
| 3.0 | Zarr-Python with `zarr_format=3`, TensorStore `zarr3` | One `zarr.json` per node, with `zarr_format: 3` and `node_type`. Array layout and codecs use extension declarations. |
| 3.1 | v3.1 core revision, with reader tests against Zarr-Python 3.4.2 and TensorStore 0.1.84 | Still uses integer `zarr_format: 3`. Extensions have a broader declaration syntax, including shorthand names and `must_understand`. Zarr-Python restored the `bytes` codec with `must_understand: true`. TensorStore rejected that member. Both readers rejected shorthand `chunk_key_encoding: "default"`. |

## Schema and family

- The official specs define JSON field layouts and extension-specific binary encodings. No normative machine-readable schema for a complete store was found. The Zarr-maintained `zarr-metadata` implementation generates Draft 2020-12 JSON Schema for v3 node documents and exposes typed definitions for v2. Treat the generated schema as an implementation reference. It can be shipped as plain JSON if pinned, regenerated from the editable upstream definitions and accompanied by the applicable MIT notice. Cross-field rules and chunk codecs still require separate checks. No schema has been added.
- Netron reader and bundled schema were absent from the upstream source listing and registration reviewed. The local Netron checkout was unavailable.
- Closest catalog family is **Companion-file sets**. Use scanner `Claim` as the grouping reference for a directory, `lazy/json` for metadata and `lib/codecs.py` for supported byte codecs. For OCDBT, identify arrays from logical store keys and bounded values exposed by the [OCDBT container](FORMAT-tensorstore-ocdbt.md).

## Identification

- No format-wide binary magic or trailer. Use the exact metadata basename or final logical key component. `.zarr` is a directory naming convention. A ZIP signature or the OCDBT manifest magic identifies the backing container.
- In the first 4 KiB of a metadata value, look for a UTF-8 JSON object after whitespace. When the full value fits, check parsed top-level fields. For `.zarray`, require integer `zarr_format: 2` and a plausible array layout with `shape`, `chunks` and `dtype`. For `.zgroup`, require integer `zarr_format: 2`. For `zarr.json`, require integer `zarr_format: 3` and `node_type` of `group` or `array`, with layout fields for arrays. Field order can vary. For partial JSON or fields outside the window, keep a basename match weak. Lexical matches inside attributes or strings supply no structural evidence. A tail window adds no defined evidence.
- Candidate ranking is `Rank.STRUCTURE` for a recognized key with matching parsed metadata and `Rank.EXTENSION` for name-only fallback. Generic JSON, `.zattrs` alone and numeric chunk keys cannot establish Zarr. N5 can also have nested numeric keys but uses `attributes.json`. TensorStore v2 supports a custom `metadata_key`, which needs writer context or stronger JSON structure evidence than a version field alone.

## Samples

The synthetic [lab](../../tests/labs/zarr/README.md) gives the exact command.
[Historical observations](../../tests/labs/zarr/observations-v1.json) and
[modern observations](../../tests/labs/zarr/observations.json) record sizes, SHA-256
digests, parsed JSON and exact binary values. OCDBT containers are outside
the size denominator in the table. Identical logical data can have different
physical placement or be inline in a compressed B+tree node.

| Specimen | Zarr version | Logical stored bytes | Checks |
| --- | --- | ---: | --- |
| Zarr-Python historical zlib array | 1 | 270 | Exact metadata, attributes, one compressed chunk and an omitted fill chunk. |
| TensorStore regular v2 dot and slash | 2 | 171 each | Directory and OCDBT give identical values for each variant. |
| TensorStore regular v3 default / v2-compatible keys | 3 | 285 / 280 | Same array and bytes across both backends for each variant. |
| Edited v3.1 required codec / shorthand key encoding | 3 | 336 / 301 | Same TensorStore payloads as v3 default. Only Zarr-Python restored the required-codec variant. |
| TensorStore shard index at start / end | 3 | 543 / 518 | Exact index, two inner payloads, two missing entries. |
| Zarr-Python consolidated group | 2 / 3 | 607 / 1,487 | Group and child metadata, attributes, two chunks. |
| TensorStore BF16 | 3 | 267 | Three little-endian 16-bit payload values. |
| CPU Orbax OCDBT `weights` | 3 | 650 | Four Zstandard-compressed shards and one metadata value. |
| [pi05-robotwin Orbax publication](https://huggingface.co/niejunnan25/pi05-robotwin/blob/7788089ca2a0b5e73dc493bc0fb3da28aeabb194/manifest.json) | 2 | Partial evidence | [OCDBT investigation](FORMAT-tensorstore-ocdbt.md#companion-files-and-logical-values) verified an inline metadata record and the referenced range of a 4,305-byte stored chunk. Chunk body and producer release remain unverified. |
| [Sedona raster fixtures](https://apache.googlesource.com/sedona-testing/%2B/e507cd5b594e2f2b8b4fda568b5ece478490c3dd/data/zarr/README.md) and [Viv OME-Zarr fixtures](https://github.com/hms-dbmi/viv/blob/main/packages/loaders/tests/fixtures/ome-zarr/README.md) | 2 / 3 | Catalog only | Additional producer coverage candidates. Sedona data is Apache-2.0. Viv fixture redistribution terms were unverified. |

## File map

Zarr maps logical keys to values. Unless a subrange is shown, a row covers
the entire value starting at offset 0. Each value in every complete generated
store is recorded in the lab. The map accounts for 100% of those logical
bytes. Backing-store containers and Orbax-level administrative metadata have
their own maps. Missing keys have no stored span.

| Specimen | Keys or value-relative spans | Meaning and evidence |
| --- | --- | --- |
| Historical v1 | `meta` 225 bytes, `attrs` 29 bytes, `0.0` 16 bytes. Within `0.0`, zlib header `[0,2)`, DEFLATE `[2,12)`, Adler-32 `[12,16)` | Entire zlib stream decodes to 8 bytes, four little-endian int16 elements. `0.1` is absent and reads as fill `-7` (E4–E5). |
| Regular v2 dot / slash | `.zarray` 147 bytes, `0.0` and `1.1` or `0/0` and `1/1` 12 bytes each | JSON and two raw big-endian Fortran-order int16 chunks (E4–E5). |
| Regular v3 default / v2-compatible | `zarr.json` 261 / 256 bytes, `c/0/0`, `c/1/1` or `0.0`, `1.1` 12 bytes each | JSON and two raw little-endian C-order int16 chunks (E4–E5). |
| Edited v3.1 required codec / shorthand key encoding | `zarr.json` 312 / 277 bytes, `c/0/0` and `c/1/1` 12 bytes each | Same chunk extents as the regular default store. One metadata declaration changes in each variant (E2). The flagged codec also passed the Zarr-Python readback (E5). |
| Shard start | `zarr.json` 451 bytes. In `c/0/0`, index pairs `[0,64)`, CRC `[64,68)`, two chunks `[68,80)` and `[80,92)` | Pair offsets `68` and `80` are shard-relative. CRC32C `0xaa69ebb8` (E3–E5). |
| Shard end | `zarr.json` 426 bytes. In `c/0/0`, two chunks `[0,12)`, `[12,24)`, index pairs `[24,88)`, CRC `[88,92)` | The stored metadata omits location, which defaults to end. CRC32C `0x1ea39de3` (E3–E5). |
| Consolidated group v2 | Root `.zattrs` 27, `.zgroup` 22, `.zmetadata` 322. Child `weights/.zarray` 210, `weights/.zattrs` 2, `weights/0.0` and `weights/1.1` 12 bytes each | Consolidated `metadata` maps relative metadata keys to the same objects as the individual documents (E4–E5). |
| Consolidated group v3 | Root `zarr.json` 945, child `weights/zarr.json` 518, `weights/c/0/0` and `weights/c/1/1` 12 bytes each | Root inline attributes and inline consolidated child metadata (E4–E5). |
| BF16 | `zarr.json` 261 bytes, `c/0` 6 bytes | Dtype `bfloat16`. Bytes `80 3f 00 c0 00 3f` give 1, −2, 0.5 (E4–E5). |
| Orbax | `weights/zarr.json` 486 bytes. Four keys `weights/c/{0,1}/{0,1}` 41 bytes each. Each has Zstd `[0,21)`, index pair `[21,37)`, CRC `[37,41)`. | All five values are inline in the merged OCDBT leaf. The index pair is `(0,21)` and CRC32C is `0xae276c14` in each shard (E3–E5). |

The generated Orbax item also has filesystem-level `_CHECKPOINT_METADATA`,
`_METADATA`, `commit_success.txt`, `manifest.ocdbt`, `d/` and
`ocdbt.process_0/`. These sit outside the logical Zarr key map. The
Zarr metadata declares shape `[4,6]`, `int16`, default chunk key encoding,
outer and inner shapes `[2,3]`, and an end index. Its inner pipeline uses
little-endian `bytes` then `zstd` level 3 with frame checksum disabled.
Independent decompression returned exactly 12 bytes for each inner chunk and
matched Orbax's restored values `0…23` in a 4 × 6 array (E5).

## Structures

| Structure | Deterministic fields and extent rules |
| --- | --- |
| Historical v1 array metadata | `meta` is UTF-8 JSON with integer `zarr_format: 1`, `shape`, `chunks`, `dtype`, `compression`, `compression_opts`, `fill_value` and `order`. Separate `attrs` is UTF-8 JSON. Dot-separated chunk coordinates name the compressed values. The sampled zlib stream begins at the start of its value and consumes the complete extent (E5). |
| v2 array metadata | UTF-8 JSON `zarr_format`, `shape`, `chunks`, `dtype`, `compressor`, `fill_value`, `order`, `filters`, optional `dimension_separator`. Scalar dtype examples and both separators are verified (E5). The spec permits structured dtype lists. Decode compression before reversing filters. |
| v3 array metadata | UTF-8 JSON `zarr_format`, `node_type`, `shape`, `data_type`, `chunk_grid`, `chunk_key_encoding`, `fill_value`, `codecs`. A regular grid uses `configuration.chunk_shape`. `attributes`, `dimension_names` and `storage_transformers` are optional. Decode the declared pipeline in reverse. The `bytes` codec supplies endianness for the sampled fixed-width types (E5). |
| Regular grid | For each axis with length `s` and chunk length `c > 0`, there are `(s+c-1)//c` cells. Cell `i` starts at `i*c`, with valid extent ending at `min((i+1)*c,s)`. Verified raw fixed-width chunks have `product(chunk_shape)*itemsize` stored bytes, including edge padding (E4–E5). |
| Chunk key | v2 defaults to dot-separated coordinates and accepts `dimension_separator: "/"`. V3 default prefix is `c` with slash separation. V3 `v2` naming defaults to dots without a prefix. The v3 scalar spellings `c` and `0` follow the cited extension specs and were not sampled. |
| Indexed shard | Outer grid shape divided by inner chunk shape gives inner counts per axis, with exact divisibility required. The sampled index is a C-order grid of 16-byte records. Each record has a u64le offset at +0 and u64le encoded length at +8, relative to the whole shard value. Index location is start or end, end by default. The verified `bytes` + `crc32c` chain adds a four-byte little-endian unmasked CRC32C over the pairs to `16 * product(inner_counts)` bytes. The pair `(2^64−1,2^64−1)` means fill (E3–E5). Other fixed-size index codec chains are specified but were not sampled. |

The synthetic shards use inner coordinates `(0,0),(0,1),(1,0),(1,1)` in
index order. Both middle pairs are all `ff`. Checked spans cover the complete
fixture. The sharding spec permits append-only strategies that leave older
index and payload bytes in a value. Any such gaps stay opaque, with no
requirement that all production shards tile like the fixtures.

## Tensors, graph and provenance

Each array's path gives its name. Dtype, shape, fill and stored order come
from its metadata. A tensor has several independent value extents, so give
each chunk its stored range and track logical decoded size separately.
The lab's regular array has shape `[3,5]`, dtype int16 and a logical length
of 30 bytes. It stores two 12-byte chunks. The interior chunk contains
1 through 6. The edge chunk contains 9 and 10 in the in-bounds first row
and four fill positions outside it. Both producer layouts restore the
same array (E5). Data at the other two grid coordinates comes from the
declared fill `-7` after complete key enumeration. For v2, a null fill
leaves absent values undefined under the spec.

Preserve application attributes in `.zattrs` or inline `attributes`
where present. A Zarr version identifies the storage format and the array
hierarchy gives grouping. The sampled Zarr metadata gives no model graph
or producer release string. Graph inference and Orbax's PyTree metadata
belong to the corresponding model or checkpoint reader.

## Companion files and dependencies

Use the directory root or the owning key-value snapshot to resolve keys.
Keep offsets relative to their extraction or shard value; a compressed
inline OCDBT value may have no direct physical subrange. `yannt-5bv.5`
provides OCDBT key/value lookup for that mode. `yannt-7j7` tracks Zstandard
support. The OCDBT object codec and Zarr inner codec each own their input
and output ranges. Plain directory metadata and supported raw chunks can
proceed independently.

The indirect OCDBT fixture verifies separate file byte ranges behind
logical keys. The fixture uses distinct writer prefixes for values and
tree nodes so removing one value file leaves the root readable. In a
copied store with a data companion removed, TensorStore
0.1.84 reported the absent coordinate `0/1` as `missing` and the listed
`0/0` as a zero-byte `value`. Its typed Zarr read failed for insufficient
data. The remaining metadata stayed readable (E4–E5). Keep the listed
key, reference and diagnostic in pparse. Treat an absent coordinate as
fill only when lookup or enumeration can establish absence.

## Inferences and test vectors

| Claim | Evidence and counter-check |
| --- | --- |
| The v1 marker is the integer in `meta`, with `attrs` and a dot-separated chunk corroborating the layout. | E5. The original writer produced exactly these keys. Independent zlib decoding consumed all 16 stored bytes and returned the expected 8 bytes, and the writer's reader restored omitted elements as `-7`. |
| The backend is independent of the Zarr value layout. | E4–E5. All four regular variants matched byte-for-byte between directory reads and OCDBT lookups. The indirect specimen matched the file ranges advertised by its B+tree leaf. |
| Logical size and stored chunk length describe different extents. | E4–E5. The edge chunk has two in-bounds elements and stores six int16 values. Checking both Fortran big-endian and C little-endian specimens detects a mistaken universal layout. |
| Shard offsets are relative to the whole shard value. | E3–E5. Moving the index from end to start shifts both payload offsets by 68 and changes the index CRC. The decoded payloads remain 12 bytes each. The two missing pairs have no payload span. |
| The Orbax sample uses two independent Zstandard layers. | E3–E5. The OCDBT manifest config declares Zstandard for its objects. In the decoded leaf each stored shard points to one Zstandard frame inside the shard. The index CRC checks only the raw index pair. |
| A missing key and missing bytes behind a listed key have different outcomes. | E4–E5. The directory/OCDBT baseline restores omitted cells as fill. Removing a data companion kept the referenced key listed and made typed array decoding fail. |
| Known v3.1 declarations need compatibility testing independently of the major version. | E2 for the two controlled edits, with `zarr_format: 3` and both payloads unchanged. Zarr-Python restored the required known codec (E5). The shorthand variant only has spec and negative reader evidence. |

Exact range and coverage vectors are in [File map](#file-map). Each
synthetic complete map covers 100% of its logical stored values. The
fixtures contain arrays and groups, with zero model ops.

## Schemas

The fixture JSON matched the documented fields. No schema is shipped in
this phase. Use the existing JSON parser and validate the format's
cross-field invariants on top. A generated schema should follow the
provenance and regeneration rules under [Schema and family](#schema-and-family).

## Open questions / next session

- Scalar and zero-size axes, structured v2 dtypes, extra codecs, and storage
  transformers remain outside the measured matrix. Keep unsupported
  encodings opaque. Add targeted producer fixtures before enabling these
  representations. Keep v1 as a negative control for the planned v2/v3
  parser scope. Full v3.1 extension support needs additional reader and
  producer evidence, especially shorthand and unknown required extensions.
- The consolidated sample verifies matching copies. Test stale or
  consolidated-only metadata separately before using consolidated metadata
  as a fallback. Metadata provenance and conflicts should stay visible.
- The published v2 Orbax chunk's payload was not fetched. End-to-end
  reconstruction for the generated and published OCDBT paths requires
  pparse's OCDBT and Zstandard integration.

## Parser behavior

`pparse zarr view PATH` accepts an array or group directory, a metadata file,
or an OCDBT directory. `obj.array(path)` reports shape and chunk coordinates.
Use `chunk(index)` for exact stored availability and `load_chunk(index)`
for a clipped decoded chunk. The view only supplies fill after the key
namespace or the shard index establishes absence. It preserves unavailable
listed values and unsupported extension declarations. Direct metadata takes
precedence over consolidated copies. Stale copies are reported.

Verified directory and OCDBT layouts match the logical byte totals above.
The generated Orbax store restores all 24 elements through two independent
Zstandard layers. Its four stored shards use 41 bytes each. The scanner
resolves both normal and archive companion keys and can expose Zarr arrays
inside an OCDBT snapshot. Zarr v1, structured arrays, and unrecognized
transformers and codec chains remain outside the supported projection.
