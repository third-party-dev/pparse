# FORMAT: TensorFlow sorted-string table

Status: parser implemented | Updated: 2026-12-13
Blocked: none for the verified raw and Snappy block variants.
Producers: TensorFlow TensorBundle and legacy TensorSlice writers. Extensions: `.index` (V2), `.ckpt` or application-specific (V1). Beads: `yannt-5bv.6`.

## Sources

Accessed 2026-12-13.

| Source | Kind | Scope and license |
| --- | --- | --- |
| [XLA/TSL format.h](https://raw.githubusercontent.com/openxla/xla/main/xla/tsl/lib/io/format.h), [format.cc](https://raw.githubusercontent.com/openxla/xla/main/xla/tsl/lib/io/format.cc) and [table builder](https://github.com/openxla/xla/blob/main/xla/tsl/lib/io/table_builder.cc) | Official implementation | Footer, block extents, compression IDs and masked CRC32C. Apache-2.0. |
| [LevelDB table format](https://github.com/google/leveldb/blob/main/doc/table_format.md) | Upstream format documentation | Shared SSTable footer and block layout. BSD-3-Clause. |
| [TensorBundle writer v2.22.0](https://raw.githubusercontent.com/tensorflow/tensorflow/v2.22.0/tensorflow/core/util/tensor_bundle/tensor_bundle.cc) and [tensor_bundle.proto](https://raw.githubusercontent.com/tensorflow/tensorflow/v2.20.0/tensorflow/core/protobuf/tensor_bundle.proto) | Official | V2 empty-key header, shard references, protobuf metadata and current uncompressed metadata writer. Apache-2.0. |
| [SavedTensorSlices schema](https://android.googlesource.com/platform/external/tensorflow/+/e5213e91eb9/tensorflow/core/util/saved_tensor_slice.proto) and [TensorSlice key API](https://fossies.org/linux/misc/tensorflow-2.21.0.tar.gz/tensorflow-2.21.0/tensorflow/core/util/saved_tensor_slice_util.h) | Official sources via mirrors | V1 metadata and data protobuf, and ordered binary tensor/slice keys. Apache-2.0. |
| [LevelDB 1.23 internal keys](https://github.com/google/leveldb/blob/1.23/db/dbformat.h) | Official implementation | Internal key trailer and comparator used by the DB control. BSD-3-Clause. |
| [Netron tf.js](https://raw.githubusercontent.com/lutzroeder/netron/main/source/tf.js) and [tf-proto.js](https://github.com/lutzroeder/netron/blob/main/source/tf-proto.js) | Third-party reader | `TensorBundle.Table` follows the index, decodes raw/Snappy blocks and selects TensorFlow payloads. It skips block CRC verification. MIT. |
| [Raw Snappy format](https://raw.githubusercontent.com/google/snappy/main/format_description.txt) | Official codec description | Varint decoded length and literal/copy encoding. BSD-3-Clause. |

## Versions and family

The table envelope has no separate version field. Checkpoint V1 stores serialized tensor slices in table values. V2 stores `BundleHeaderProto` at the empty key, then `BundleEntryProto` values with shard, offset and size for the data files. Bundle producer version is separate from the table layout. The public TF 1.14 fixture has a Snappy data block, while the v2.22.0 fixture has uncompressed metadata. This is evidence of the need to support both compression IDs.

The envelope has an official binary layout without a machine-readable schema. The official TensorFlow protobufs for values can be shipped as data by the checkpoint layer. Netron includes both a reader and TensorFlow payload schemas. The closest family is “Partitioned proprietary container” for its offset/size table shape, despite the public SSTable format. Model the footer-first index on `lazy/zip` and bounded offset reads on `lazy/hdf5`.

## Identification

- Read the last 48 bytes. The last eight must be `57 FB 80 8B 24 75 47 DB` (little-endian `0xdb4775248b80fb57`). Decode two bounded varint64 (offset, size) pairs for the metaindex and index from the first 40 bytes. Each extent plus its five-byte trailer must fit before the footer. No head magic.
- Matching magic supports `Rank.MAGIC` for the table family. Valid bounded handles support `Rank.STRUCTURE`. Stock LevelDB shares this magic, and RocksDB legacy block-based tables need differentiation too. Specialize to TensorFlow using coherent checkpoint values and naming/shard relationships. Use a checked empty-key header and coherent entry payloads to distinguish TensorFlow V1 from V2. Keep a generic table result when that evidence is unavailable. A generic `.index` suffix carries little evidence.
- A V2 index can be identified and partially parsed on its own. The `.data-NNNNN-of-MMMMM` siblings supply tensor values. V1 is a distinct payload case and has no such shard requirement.

## Samples

The [lab generator and recorded observations](../../tests/labs/tf-table/README.md) use CPU TensorFlow 2.22.0 and LevelDB 1.23. The generated inputs contain synthetic keys and tensor values. The lab verifies TensorFlow values through `load_checkpoint` or the corresponding Restore op. The LevelDB writer verifies values through an independent DB read and saves a native key dump.

| Fixture | Table bytes | Companion bytes | Evidence |
| --- | ---: | ---: | --- |
| Public `variables.index` | 172 | 20 | TF Serving V2, Snappy data, raw metadata blocks. |
| `v1.ckpt` | 330 | — | Modern CPU TensorFlow using the legacy Save op. Three inline tensors, including scalar and string values. |
| `v1-sliced.ckpt` | 218 | — | SaveSlices outputs one logical tensor in two inline slices. |
| `v2.ckpt.index` | 182 | 34 | SaveV2 outputs three tensor entries and one shard. |
| `v2-sliced.ckpt.index` | 204 | 32 | SaveV2 outputs two binary-key slice entries and a logical shape-only parent entry. |
| LevelDB `000005.ldb` | 4006 | — | DB compacted with an empty user key, 49 values, four raw data blocks and a Bloom-filter meta block. |

The public [TF Serving index](https://github.com/tensorflow/serving/blob/master/tensorflow_serving/servables/tensorflow/testdata/saved_model_half_plus_two_cpu/00000123/variables/variables.index) and [companion shard](https://github.com/tensorflow/serving/blob/master/tensorflow_serving/servables/tensorflow/testdata/saved_model_half_plus_two_cpu/00000123/variables/variables.data-00000-of-00001) are Apache-2.0 repository test data. The source TensorFlow version is 1.14 from the corresponding SavedModel. Their SHA-256 hashes are respectively `1cded4ed5eab13961b20ac906f3a72583d5d9fd3996023310c3463583b3b1a62` and `00185e5097160bd18bab7d6bd641cd1d81a54dd83086d48069d3687b6c71a17a`. All generated specimen hashes and exact restart arrays are in [observations.json](../../tests/labs/tf-table/observations.json).

## File map

Ranges are half-open and table-relative. The block ranges include the five-byte trailer. Every listed table tiled exactly in the independent byte walk (E4). The footer padding is part of the documented footer and was zero in each fixture.

| Fixture | Data blocks | Filter payload and trailer | Metaindex | Index | Footer |
| --- | --- | --- | --- | --- | --- |
| TF Serving | `[0,92)` Snappy | — | `[92,105)` | `[105,124)` | `[124,172)` |
| V1 whole | `[0,249)` | — | `[249,262)` | `[262,282)` | `[282,330)` |
| V1 sliced | `[0,137)` | — | `[137,150)` | `[150,170)` | `[170,218)` |
| V2 whole | `[0,102)` | — | `[102,115)` | `[115,134)` | `[134,182)` |
| V2 sliced | `[0,124)` | — | `[124,137)` | `[137,156)` | `[156,204)` |
| LevelDB | `[0,1050)`, `[1050,2110)`, `[2110,3171)`, `[3171,3711)` | `[3711,3793)` | `[3793,3846)` | `[3846,3958)` | `[3958,4006)` |

For TF Serving the stored Snappy body is `[0,87)`, byte 87 is type 1, and `[88,92)` stores masked CRC32C `0x1d3eda03`. The native Snappy codec and its ULEB128 preamble both report 100 decoded bytes. The sole restart is 0 at decoded offset 92 and the count is 1 at offset 96. Decoded-block offsets have no direct mapping back into the stored compressed payload.

## Structures

| Structure | Fields in wire order | Evidence |
| --- | --- | --- |
| Footer | Two `BlockHandle`s (metaindex then index), padding to 40 bytes, u64 LE table magic | E5 on all six tables, with bounds against the footer start. No global header or envelope-version field. |
| BlockHandle | ULEB128 offset and length, both u64, measured from the table start. Length excludes the trailer. | E5 on footer handles and the tested index/metaindex values. |
| Block trailer | u8 codec, u32 LE masked CRC32C over **stored payload plus codec byte** | E5. All 22 block checksums match, including the compressed data block. Mask rotates CRC32C right by 15 then adds `0xa282ead8` modulo 2³². |
| Entry | ULEB128 u32 shared key bytes, unshared key bytes, value length, key suffix then value | E5. Reconstruct key from the previous key's bounded prefix and suffix. Keys and values are byte strings. Codec 0 uses physical offsets, codec 1 requires decoded offsets. |
| End of an entry block | u32 LE restart offsets, then u32 LE count | E5. Offsets point to entry starts with shared length 0. An empty metaindex uses the observed 8-byte payload with restart 0 and count 1. |
| Index/metaindex | Entries share the normal restart grammar. Index values point to data blocks. Metaindex values can refer to format-specific blocks. | E5. Index keys are separators: the unsliced V2 index contains `t`, while the final stored key is `scope/words`. |
| LevelDB filter block | Filter bytes, u32 LE offsets, u32 LE array-start offset, u8 base log2 | E4 for boundaries. Fixture has 77 payload bytes, a 64-byte filter area and base log2 11. Leave filter payload opaque for initial TF table work. |

Do not require a bytewise comparator or interpret internal keys in the generic table walker. Native LevelDB's internal keys append a little-endian u64 `sequence << 8 | type` and use a comparator that treats ties by decreasing sequence. The control's empty user key is physically eight bytes. The TF records have a physically empty header key. A table can still contain arbitrary keys, so these differences narrow the evidence and the protobuf branch confirms it.

## Tensors and companion files

- **V1.** The empty key's `SavedTensorSlices.meta` holds dtype, full shape, slice list and `VersionDef`. Each nonempty record contains `SavedTensorSlices.data` with name, slice and `TensorProto` typed repeated fields. The V1 slice data in this lab uses `int_val`, `int64_val`, `float_val` or `string_val`. It does not supply a directly mapped raw tensor array. The fixtures' tensor and slice values matched TensorFlow restore.
- **V2.** The empty key's `BundleHeaderProto` carries number of shards, tensor byte order and bundle `VersionDef`. Witnesses have one little-endian shard and producer version 1. Entry metadata gives dtype, shape, shard ID, offset, size, CRC and/or slices. Use the supplied registry types for fixed widths and the extraction-relative byte range from the shard. A missing sibling should leave metadata and the expected extent visible. Name companions with `<prefix>.data-%05d-of-%05d`.
- **Slices.** V1 and V2 used the same ordered binary keys for the two equal slice shapes. For example, the first slice key is hex `0073706c6974000101028082807f`. V1 values carry named slice records. In V2 the `split` parent entry has shape [4,2] and a slice list, but no own stored extent. The two binary-key entries reference `[0,16)` and `[16,32)` in the shard. Preserve the raw keys and join by the TensorFlow slice encoding; never interpret the parent as a zero-length tensor blob.
- **Fixed-width shard checksum.** The whole V2 companion has int64 `[0,8)`, F32 `[8,24)`, and strings `[24,34)`. The raw fixed-width spans equal element count times dtype width. The table's entry checksums match masked CRC32C over raw fixed-width bytes, separately from table block CRCs. The old public fixture likewise gives five F32 spans of four bytes, covering its complete shard.
- **String shard checksum.** The 10-byte fixture span has three ULEB128 lengths (1, 0, 2), a four-byte length CRC and bytes `abc`. Both verified string CRCs use decoded length integers in bundle byte order, four bytes for each length in this fixture, instead of checksumming the stored varints. The entry checksum then includes the stored length checksum and string bytes. The wider-length branch and variant tensors remain source-only.
- **Graph and provenance.** The table supplies key/value records. TensorFlow checkpoint values do not supply a computational graph here. Preserve V1/V2 identification, bundle producer/min-consumer values, and declared byte order. The TensorFlow library release is fixture provenance. It has no verified table-level field.

## Coverage and test vectors

For the generic container, the following structure figures exclude opaque application values and the filter payload. They include the documented footer padding and block trailers. A compressed body can be mapped physically even when decoding is unavailable.

| Fixture | Expected understood bytes | Other checks |
| --- | ---: | --- |
| TF Serving without codec | 85/172 (49.42%) | One opaque 87-byte body with valid stored CRC. With codec, the 100-byte decoded block contains 31 structure bytes and 69 value bytes. |
| V1 whole / sliced | 146/330 (44.24%) / 121/218 (55.50%) | 3 tensor values / 2 slices of one tensor. |
| V2 whole / sliced index | 127/182 (69.78%) / 128/204 (62.75%) | 3 tensor ranges totaling 34 bytes / 2 slice ranges totaling 32 bytes. |
| LevelDB control | 1145/4006 (28.58%) | 49 entries across 4 blocks. Index restart offsets `[0,23,47,71]`. No TensorFlow match. |

## Open questions / next session

- Additional same-magic table variants need their own footer and block evidence.
- Obtain a big-endian bundle, multi-shard bundle and wider string-length or variant fixtures before exposing those value paths as verified. Modern RocksDB-specific footer and compression variants remain outside these fixtures.

Phase A: status=identified schema=none netron=yes samples=public blockers=codec:snappy family=Partitioned proprietary container effort=M

## Parser behavior

`pparse tf-table view PATH` reports the generic footer, blocks, ordered
binary keys, lazy value readers, checksum status, and stored and decoded
coverage. `obj.checkpoint()` applies the bounded TensorFlow V1/V2 schema
only when the empty key and its records supply coherent checkpoint evidence.
`checkpoint.tensor(name)` loads verified tensor values. The scanner groups
enumerated V2 shard siblings. A missing or short shard leaves the expected
range visible through `checkpoint.shard_range(part)`.

The native LevelDB control yields 49 entries across four data blocks and
remains a generic table. The historical Serving index maps 85/172 stored
bytes as framing and keys. Its Snappy body covers 87 stored bytes and
decodes to 100 bytes, of which 31 are framing and keys. Missing codecs,
invalid checksums and unsupported blocks retain their physical extents.
The tested TensorFlow producer variants use the same verified V1/V2
protobuf subset. Variant tensors and wider string lengths remain outside
that projection.
