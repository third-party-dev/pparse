# FORMAT: TensorStore OCDBT

Status: parser implemented | Updated: 2026-12-13
Blocked: Zstandard support through the pparse codec layer for compressed objects (`yannt-7j7`). Uncompressed stores can be traversed with their referenced files. Zarr tensor reconstruction is tracked separately in `yannt-5bv.16`.
Producers: TensorStore `ocdbt` driver, including Orbax checkpoints. Names: `manifest.ocdbt`, optional numbered manifests and data files. Beads: `yannt-5bv.5`.

## Sources

Accessed 2026-12-13.

| Source | Kind | Scope and license |
| --- | --- | --- |
| [TensorStore OCDBT storage format](https://google.github.io/tensorstore/kvstore/ocdbt/index.html#storage-format) | Official spec | Manifests, version tree, B+tree, object envelopes and data file tables. TensorStore project Apache-2.0. |
| [TensorStore manifest.cc](https://raw.githubusercontent.com/google/tensorstore/master/tensorstore/kvstore/ocdbt/format/manifest.cc) and [codec_util.cc](https://raw.githubusercontent.com/google/tensorstore/master/tensorstore/kvstore/ocdbt/format/codec_util.cc) | Official implementation | Manifest variants and checksum on stored bytes, with the CRC footer outside the compression stream. Apache-2.0. |
| [TensorStore Python OCDBT dump](https://google.github.io/tensorstore/python/api/tensorstore.ocdbt.dump.html) | Official oracle API | Per-object decoded dump, byte-range locator and persisted manifest selection. Apache-2.0. |
| [Orbax checkpoint format guide](https://orbax.readthedocs.io/en/latest/guides/checkpoint/checkpoint_format.html) | Official application documentation | Composite checkpoint item directories, process stores, PyTree metadata and array keys. Orbax project Apache-2.0. |
| [Netron flax.js](https://raw.githubusercontent.com/lutzroeder/netron/main/source/flax.js) and [reader registration](https://raw.githubusercontent.com/lutzroeder/netron/main/source/view.js) | Third-party comparison | Flax MessagePack state dictionaries only. No OCDBT reader or schema found. MIT. |

## Versions and family

The documented manifest, version node and B+tree envelope version is `0`. Single and numbered manifests are storage modes within that version. Single-file mode stores configuration and a version tree in `manifest.ocdbt`. Numbered mode keeps configuration in that path and version information in `manifest.<16 hexadecimal digits>` files. The JSON dump of a numbered store presents the selected version manifest, while the anchor remains a configuration-only file on disk. Version tree generation numbers identify commits.

The layout has official binary tables, with no machine-readable schema to ship. “Companion-file sets” is the closest family. Use scanner claims for directory grouping and `lazy/hdf5` as an example of offset-linked nodes. Each TensorStore value is a key-value entry. Orbax and Zarr determine how array metadata and chunks are interpreted.

## Identification

- Object magic is big-endian u32: `0C DB 3A 2A` for a manifest, `0C DB 12 34` for a version-tree node, `0C DB 20 DE` for a B+tree node. Each is followed by total object length as u64 LE, then ULEB128 version and compression ID (0 raw, 1 Zstandard).
- Check magic, bounded length and version in the first 4 KiB. A standalone manifest's length should match the file size. A node length is relative to its containing byte range. If the object fits the identification window, verify its final u32 LE unmasked CRC32C against all preceding bytes in the object.
- Use magic alone for `Rank.MAGIC` and a consistent manifest header for `Rank.STRUCTURE`. The manifest name is a grouping hint. A bare Zarr directory, Flax MessagePack file, or raw Zstandard stream has different framing. The default `d/<32 hex digits>` data files can pack several objects and arbitrary values, so their first bytes need not carry OCDBT magic.

## Samples

The [lab generator and observations](../../tests/labs/tensorstore-ocdbt/README.md) use TensorStore 0.1.84 on CPU with Python 3.14. The files were generated locally from synthetic values. [Observations](../../tests/labs/tensorstore-ocdbt/observations.json) record specimen byte lengths, selected file digests and referenced object ranges. File identifiers and commit times vary with each run.

| Store | Physical bytes | Controls | Oracle checks |
| --- | ---: | --- | --- |
| `raw` | 289 | Single manifest, raw bodies, 8-byte inline threshold | 2 generations, 2 live keys, one inline value and one indirect value |
| `zstd` | 304 | Same values, Zstandard bodies at level 3 | Same live keys and bytes as raw |
| `history` | 12363 | Raw, arity 2, 128-byte node sizing target | 12 generations, 19 live keys, root height 5, 9 distinct historical version nodes |
| `numbered` | 1458 | Raw, numbered configuration, four value writes | Configuration-only anchor, manifests numbered 1–5, 1 live key |
| `merged` | 530 | Raw, zero-copy merge from `ocdbt.process_0/` | Both live keys resolve, including a value physically stored in the process directory |

The pinned [pi05-robotwin publication](https://huggingface.co/niejunnan25/pi05-robotwin/blob/7788089ca2a0b5e73dc493bc0fb3da28aeabb194/manifest.json) supplied four small files. Redistribution license and exact TensorStore release were not established. The files were examined locally. No large checkpoint data file was fetched.

| Public file, relative to `adjust_bottle/params/` | Stored size | SHA-256 | Decoded body size |
| --- | ---: | --- | ---: |
| `manifest.ocdbt` | 117 | `88c893011f9a78c2a8a1b0812fd5637af4739169c257b4e35f4183c7ea5db5c7` | 90 |
| `d/c16fcbae2e89d8bc2bd261fa5149aa8a` | 2308 | `a9bbc5f027d6e1315181681a4f99c60ad5d769c73069f4687051392bbcd2b53d` | 12315 |
| `ocdbt.process_0/manifest.ocdbt` | 655 | `09354a85e07e6f7720bf0a0356ee429c41e3147b0a5ac2b7a653f82c3fb24eff` | 778 |
| `ocdbt.process_0/d/c8679fa4f8013420ee31f7599d16a26a` | 2292 | `e6aac985ce7cccd53a070487ae8097add792abaac292170cb21ebbc7d15aaeb8` | 12299 |

## File map

Ranges are half-open, relative to each physical file unless stated otherwise. The raw and compressed specimens used the same inline and indirect values.

| File or region | Physical ranges | Interpretation and evidence |
| --- | --- | --- |
| `raw/manifest.ocdbt` | `[0,14)` header, `[14,130)` body, `[130,134)` CRC | E5. Config is `[14,38)`, followed by the file table and version vectors. Generation 2 points at data offset 64, length 91. |
| Raw data file | `[0,64)` indirect value, `[64,78)` node header, `[78,151)` node body, `[151,155)` CRC | E5. Six bytes at `[145,151)` are the inline value. Opaque as application values, both value ranges match user-supplied fixture bytes. |
| `zstd/manifest.ocdbt` | `[0,14)` header, `[14,136)` Zstandard body, `[136,140)` CRC | E5. Stored CRC validates independently of decompression. |
| Zstandard data file | `[0,64)` indirect value, `[64,78)` header, `[78,160)` Zstandard body, `[160,164)` CRC | E5. Six inline bytes occupy `[67,73)` of the **decoded body**. No physical byte slice identifies that value. |
| `numbered/manifest.ocdbt` | `[0,14)` header, `[14,38)` config, `[38,42)` CRC | E5. Kind 1 ends at config. Each numbered sibling is kind 0 with a full version body. |
| `history` example version node | `[852,973)` in the file identified by the lab observations | E5. Height 2, two children ending at generations 4 and 8. The latest generation is 12. The union of manifest, all reachable nodes and referenced values locates 12146 of 12363 bytes. Keep the remaining 217 bytes opaque. |
| Public manifest and root files | All four have 14-byte envelope headers and four-byte trailers. Their bodies occupy the middle. | E5. Each manifest's latest root reference exactly tiles one separate node file at offset 0. Both nodes contain 106 entries, 52 inline and 54 indirect. We verified the node checksums and compared every entry descriptor against the upstream dump. |

For `numbered`, decoded manifests and all references from the selected snapshot locate 1387/1458 bytes. Older retained snapshot files can leave bytes outside the selected view. For `merged`, following the parent manifest locates 305/530 bytes of the lab directory. The remaining 225 bytes are the separate process manifest and its original B+tree root. They can be accounted for by inspecting the child store independently.

## Structures

| Structure | Fields in wire order | Evidence |
| --- | --- | --- |
| Envelope | u32 BE magic, u64 LE total stored length, ULEB128 version, ULEB128 compression, body, u32 LE CRC32C | E5 on all manifest/node types. The CRC is unmasked and covers every stored byte preceding it, including the compressed stream. Header is 14 bytes on v0 samples. |
| Manifest config | 16 UUID bytes, ULEB128 kind, inline-size setting, decoded-node-size setting, u8 version arity log2, ULEB128 compression config ID, optional i32 LE Zstandard level | E5. Compression setting for writing is separate from the envelope codec. The public specimens store level 0 and the oracle omits that default. |
| Manifest version body | File table, version-root entries, version-tree child entries with explicit u8 heights | E5. Present for kind 0, absent for kind 1. Numbered filename suffix is sixteen hexadecimal digits for that file's latest generation. |
| Data file table | Count, prefix lengths (omits first), suffix lengths, base lengths, then suffix bytes. Numeric arrays use ULEB128. | E5. Rebuild each byte path with the preceding prefix, then split it at base length. The merged sample has base `ocdbt.process_0/` and suffix `d/<id>`. |
| Version node | u8 arity log2 and u8 height, file table, then leaf or interior columns | E5 on leaf and interior history nodes. Arity agrees with the manifest. |
| Version-root entries | Count, generation, root height (u8), file ID, offset, length, three statistics columns (key count, tree bytes, indirect bytes), then u64 LE commit-time column | E5. Except as marked, count and columns are ULEB128. Empty root observed with offset and length both `2^64−1`, no B+tree to read. |
| Version interior entries | Count, generation, file ID, offset, length, generation-count columns, u64 LE commit times, explicit height column only inside the manifest | E5. Internal version node children have implied height one less than the parent. |
| B+tree common prefix | u8 height, file table, ULEB128 entry count, then columnar entries | E5 on depth 0–5. A nonzero height selects interior records. |
| B+tree leaf | Key-prefix lengths (omits first), suffix lengths, concatenated suffix bytes, value lengths, value kinds, indirect file IDs and offsets, concatenated inline bytes | E5, exact ends and all upstream keys/values checked on local fixtures. Numeric columns are ULEB128. Kind 0 is inline, kind 1 indirect. The latter's length comes from the value-length column. |
| B+tree interior | Key-prefix lengths (omits first), suffix lengths, subtree-common-prefix lengths, suffix bytes, child file ID/offset/length, three statistics columns | E5. Compose the child key prefix from the parent's inherited prefix and the initial bytes of this entry's reconstructed relative key. The ordered full keys agree with the independent latest-generation list. |

## Companion files and logical values

Treat a reference as a file table entry plus offset and length. Use the inherited base followed by the entry base plus relative suffix to locate the file. Pass only the inherited base plus entry base to further descendants. File indices are local to one table. The format allows prefixes beyond `d/`. The lab verified a process-local indirect value and prefix reconstruction across interior B+tree nodes. In tested merges the output B+tree nodes were written in the parent. A nested nonempty inherited file base is specified upstream and remains unverified on an emitted node fixture.

Resolve paths only against enumerated companions of the input extraction. A missing file still leaves the reference, key and declared length visible. Validate file bounds and object kind before interpreting a referenced range. Verify CRC before decompression and bound decoded bytes independently of untrusted config fields. The writer's decoded-node size setting is a target, not an input admission limit.

OCDBT supplies keys and bytes. No generic dtype, tensor shape, or model graph is defined by this layer. In the public root, an inline `.zarray` record for the encoder normalization bias contains Zarr v2 dtype `<f4`, shape/chunks `[1152]` and Zstandard chunk codec. Its sibling `/0` value points to offset 0, length 4305 in a process data file. The same reference in the process-local root has an empty base prefix. This establishes the metadata-to-chunk route without reading the large checkpoint data. Zarr interpretation is tracked in `yannt-5bv.16`. Zstandard wrapping of OCDBT objects is independent of any value codec.

Provenance available at this layer is manifest UUID, envelope version, writer config, generation numbers and commit timestamps. The byte format has no observed TensorStore/Orbax release field.

## Inferences and test vectors

- E3 for stored CRC, E4 for exact object extents, and E5 for the columnar layouts. An independent byte walk agreed with `tensorstore.ocdbt.dump` across the generated fixtures. A separate key walk reconstructed all live value bytes and resolved generations 1–12 in the history fixture.
- E3 on numbered selection. Every observed numbered leaf file reports the same latest generation as its filename. The anchor config agrees with the selected generation config aside from its wire manifest kind.
- E4 for the raw data file. The header, two value extents, B+tree structure and CRC tile 155 bytes without holes. Raw structure coverage excludes 70 opaque value bytes and is 219/289 (75.78%) over both files. With Zstandard available, both stored object boundaries and their decoded bodies are accounted for, and the 64-byte indirect value remains opaque. Without it, only the 18-byte envelope of the 140-byte anchor is understood and its referenced root cannot be discovered from that anchor.
- E4 for the public sample roots. Each latest manifest's key-count statistic equals the number of physical leaf entries. The two stores have the same logical entries with different path bases for indirect values.

## Open questions / next session

- Compare the synthetic chained-base fixture with a TensorStore writer that emits the same file-base topology.
- Test incomplete numbered sets, missing companion paths, older unreachable bytes and shared ranges across versions in Phase E. Zarr v3 and tensor chunk reconstruction belong to the Zarr/Flax work.

Phase A: status=identified schema=none netron=no samples=public blockers=codec:zstd family=Companion-file sets effort=L

## Parser behavior

`pparse ocdbt view PATH` accepts the anchor file or the store directory.
`obj.versions()` lists retained generations and `obj.snapshot(generation)`
provides ordered ranges and point lookup. When a numbered manifest fails
validation, default selection considers older candidates. Explicit reads
require the requested generation to be present and consistent.

The scanner resolves companions from its filtered directory or archive
entries. Standalone views enumerate the anchor directory without following
symlinks. A component recorded in a manifest supplies a lookup key for this
namespace. Missing and out-of-bounds ranges stay visible. Stored CRC32C is
verified before parsing a node or starting its Zstandard decoder. The
Zstandard implementation uses Python 3.14's
[compression.zstd](https://docs.python.org/3.14/library/compression.zstd.html)
and leaves a bounded opaque body where that optional standard-library module
is unavailable.

The previously saved raw, compressed, history, numbered and merged
TensorStore oracles match the parser's live key and value bytes. The
history case also enumerates all 12 generations. A synthetic test composes
two nonempty inherited bases and resolves an indirect value in the resulting
third-level directory, with a scanner exclusion test for that same file.
