# FORMAT: tf

Resolution: "tf" (TASK-63, `ident/extensions.py:750-762`) is not one file format but a **family of TensorFlow
artifacts built on three carriers**: protobuf (binary and text), a LevelDB-style table (`.index`), and
length-framed records. Distinct on-disk artifacts found in sources:

| # | Artifact | Carrier | In scope for TASK-63? |
| --- | --- | --- | --- |
| 1 | **Frozen/plain `GraphDef`** (`.pb`, `.graphdef`); weights as `Const` nodes with `TensorProto` | protobuf `tensorflow.GraphDef` | Yes (core) |
| 2 | **`MetaGraphDef`** (`.meta`, also `.pb`) from `tf.train.Saver`/`export_meta_graph` | protobuf | Yes |
| 3 | **SavedModel** directory: `saved_model.pb` (`SavedModel{meta_graphs}`), `variables/variables.index` + `variables/variables.data-NNNNN-of-MMMMM`, `assets/`, `assets.extra/`, `fingerprint.pb`, `keras_metadata.pb` | protobuf + TensorBundle + companions | Yes (core; companion-file set) |
| 4 | **Checkpoint / TensorBundle V2**: `<prefix>.index` + `<prefix>.data-NNNNN-of-MMMMM` (+ text `checkpoint` file) | LevelDB-style table + raw data shards | Yes (core) |
| 5 | **Legacy V1 checkpoint**: single `<prefix>.ckpt` file, same table carrier holding `SavedTensorSlices` | table | Yes, low priority (Netron reads it, `tf.js:1304,1344-1380`) |
| 6 | **Memory-mapped GraphDef** (`.pbmm`, DeepSpeech-style) | protobuf directory + raw regions + u64 footer | Yes, low priority |
| 7 | **Text protobuf** `.pbtxt` / `.prototxt` / `.pt` / `.txt` (GraphDef, MetaGraphDef, SavedModel text, `saved_model.pbtxt`) | protobuf text | `lazy/protobuf_text` parses the text grammar. The TensorFlow reader supplies schema interpretation and model detection tags |
| 8 | **TensorFlow event files** `events.out.tfevents.*` (can embed `graph_def` / `meta_graph_def`) | TFRecord framing + `tensorflow.Event` protos | Optional; framing and bounded graph payloads verified in [TFRecord](FORMAT-tfrecord.md) |
| 9 | **TFRecord** datasets (`*.tfrecord`) | TFRecord framing (+ `tf.train.Example`) | **Out of scope**: dataset shard, not a model; only the framing is shared with 8 |
| 10 | **TensorFlow.js** `model.json` + `group1-shard1of1.bin` (graph-model) | JSON + raw shards | **Out of scope** here (Netron reads it under `tf.js`, `:186-193,229-231`); name it as a sibling, no task exists |
| - | **TFLite** (`.tflite`) | FlatBuffers | Not here: own task (TFLite) |
| - | **Keras** (`.h5`, `.keras`, SavedModel-Keras graph in `keras_metadata.pb`) | HDF5 / zip | Not here: [FORMAT-keras.md](FORMAT-keras.md) (TASK-41). `keras_metadata.pb` (a `SavedMetadata` proto sitting inside a SavedModel dir) is only *recognised and skipped* by Netron's TF reader (`tf.js:111-114`); its parsing belongs to the Keras task |

Corrections to the task text and `ident/extensions.py`:
- The extension list `.pb .meta .pbtxt .prototxt .txt .pt .json .index .ckpt .graphdef .pbmm` is Netron's
  registration list for `tf.js` (the checks in `tf.js:13,30,186,195,216`), not a list of what TensorFlow itself writes.
  TF writes `.pb`, `.pbtxt`, `.meta`, `.index`, `.data-*`, `.ckpt`-prefixed names; `.graphdef` and `.pbmm` are
  conventions of third parties (e.g. `convert_graphdef_memmapped_format` for `.pbmm`, `memmapped_file_system.h:28-31,45-48`).
  `.txt`, `.pt`, `.json` are only text-protobuf / tfjs fallbacks.
- The comment on `extensions.py:751` is Netron's tuple: it adds the name patterns `*.data-NNNNN-of-NNNNN`,
  `events.out.tfevents.*`, `*group<N>-shard<N>of<N>(.bin)` and `.zip`; none of those are in the `exts` list.
- `.ckpt` alone is ambiguous: TF1 V1 single file, a *prefix* of a V2 bundle (no such file exists, only `.ckpt.index`
  / `.ckpt.data-*`), or a PyTorch/other checkpoint (`extensions.py:353,643`). `.index` is only TF if its last 8 bytes
  are the table magic (below).
- `.pb` is also used by ONNX `TensorProto`/`ModelProto`, Caffe2 (`predict_net.pb`), Keras `keras_metadata.pb`, UFF, etc.;
  Netron carves these out in `tf.js:38-45,111-123`. Discrimination is by protobuf tag/wire-type signature, not by name.

Status: complete   Updated: 2026-12-22
Blocked: none
Producer(s): TensorFlow 1.x (Saver, `freeze_graph`, SavedModel builder), TensorFlow 2.x (`tf.saved_model.save`, `tf.train.Checkpoint`, `model.save`), `convert_graphdef_memmapped_format` (pbmm), TF Hub legacy modules        Extensions: .pb .meta .pbtxt .index .data-NNNNN-of-MMMMM .ckpt .graphdef .pbmm (+ .prototxt .pt .txt for text)        Beads: yannt-bgf

Priority note: Phase A: status=identified schema=official netron=yes samples=public blockers=container:tf-table,container:tfrecord,codec:snappy family=Protobuf graph (+ weights inside or beside) effort=M

## Sources
Access date for all web sources and the local Netron checkout: 2026-12-04. "Line numbers valid" means the raw file at that date.

| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| Netron `source/tf.js` (local checkout, commit dd82f5d) | RE, validated against real files ("Experimental" header, `tf.js:1`) | All detection logic (`:12-245`), SavedModel open (`:251-278`), TensorBundle V1/V2 reader (`:1301-1407`), table + block reader incl. Snappy (`:1409-1488`), event reader (`:1595-1654`), pbmm (`:606-664`), tfjs (`:420-480`) | MIT. Netron has a reader: yes. Best single source for "how to tell them apart". |
| Netron `source/tf-proto.js` | RE (JS rendering of the TF `.proto` set: SavedModel, MetaGraphDef, GraphDef, BundleHeaderProto, Event, MemmappedFileSystemDirectory, ...) | Field numbers | MIT. Generated-style code; do not copy, regenerate from the official `.proto`. |
| Netron `source/tf-metadata.json` | RE | Op signatures (1566 ops, includes `Switch Merge Enter Exit NextIteration While StatelessWhile If PartitionedCall StatefulPartitionedCall Const VarHandleOp`) | MIT. Op names only matter for the Graph view. |
| Netron `source/view.js:7557` | RE | Recognises text `tensorflow.CheckpointState` (`checkpoint` file: tags `model_checkpoint_path`, `all_model_checkpoint_paths`) | MIT. |
| tensorflow/tensorflow `tensorflow/core/protobuf/saved_model.proto` (https://raw.githubusercontent.com/tensorflow/tensorflow/master/tensorflow/core/protobuf/saved_model.proto) | Official | `SavedModel{saved_model_schema_version=1 (int64), meta_graphs=2}` (`:34,37`) | Apache-2.0. |
| `.../protobuf/meta_graph.proto` | Official | `MetaGraphDef` fields 1-7 (`meta_info_def`, `graph_def`, `saver_def`, `collection_def`, `signature_def`, `asset_file_def`, `object_graph_def`, `:88-108`); `MetaInfoDef` incl. `tensorflow_version=5`, `tensorflow_git_version=6`, `tags=4`, `stripped_default_attrs=7` (`:53-86`) | Apache-2.0. |
| `.../framework/graph.proto`, `node_def.proto`, `function.proto`, `versions.proto`, `tensor.proto`, `tensor_shape.proto`, `attr_value.proto`, `types.proto` | Official | `GraphDef{node=1, library=2, version=3 (deprecated), versions=4, debug_info=5}`; `NodeDef{name=1, op=2, input=3, device=4, attr=5 map}` (`node_def.proto:33,37,44,66,80`); `VersionDef{producer=1,min_consumer=2,bad_consumers=3}`; `TensorProto.tensor_content=4` bytes, typed `*_val` fields (`tensor.proto:54,63,75`); `DataType` enum values 0-34 and `_REF` 101+ (`types.proto:31-72,78+`) | Apache-2.0. |
| `.../protobuf/tensor_bundle.proto` | Official | `BundleHeaderProto{num_shards=1 int32, endianness=2 (LITTLE=0, BIG=1), version=3}` (`:42,49-53,56`); `BundleEntryProto{dtype=1, shape=2, shard_id=3, offset=4 int64, size=5 int64, crc32c=6 fixed32, slices=7}` (`:62-80`) | Apache-2.0. |
| `tensorflow/core/util/tensor_bundle/tensor_bundle.h` and `.cc` | Official | Bundle layout and naming (`.h:15-30`), header key is the empty string, first in the table (`.h:105-107`; `.cc:80`), version constants producer 1 / min consumer 0 (`.cc:70-72`), `data_alignment` option default 1 (`.h:~127`; `.cc:496-502,573`), metadata table written uncompressed by the current writer (`.cc:640-643`), string tensor layout (`.cc:339-395`), `.tempstate` temp names (`.cc:521-523`) | Apache-2.0. Doc comment and code agree. |
| `xla/tsl/lib/io/format.h`, `format.cc` (openxla/xla; TF's `lib/io/format.h` only re-exports it, `tensorflow/core/lib/io/format.h:19-33`) | Official | Table footer: `kEncodedLength = 2*BlockHandle::kMaxEncodedLength + 8` (`format.h:79`, `kMaxEncodedLength = 10+10`, `:52`), magic `0xdb4775248b80fb57` (`:89`, derived from sha1 of the leveldb URL, `:86-88`), `kBlockTrailerSize = 5` = 1-byte type + 32-bit crc (`:92-93`); footer written as padded handles then two LE u32 of the magic (`format.cc:54-56`) | Apache-2.0. The table is a LevelDB derivative. |
| `xla/tsl/lib/io/table_builder.cc` | Official | Block compression types (`kNoCompression`, `kSnappyCompression`; Snappy output kept only if smaller than raw by > 1/8, `:178-189`); index block restart interval 1 (`:109`) | Apache-2.0. |
| `xla/tsl/lib/io/record_writer.h` / `.cc`, `record_reader.cc`; `xla/tsl/lib/hash/crc32c.h` | Official | TFRecord framing: `uint64 length; uint32 masked_crc(length); byte data[length]; uint32 masked_crc(data)` (`record_writer.h:61-66`), mask = rotate-right-15 plus `0xa282ead8` (`crc32c.h:49-59`) | Apache-2.0. |
| `tensorflow/core/util/memmapped_file_system.h`, `.proto`, `memmapped_file_system_writer.cc` | Official | `.pbmm` layout: last 8 bytes = little-endian u64 offset of a `MemmappedFileSystemDirectory` proto; element `{offset=1 u64, name=2, length=3 u64}`; root GraphDef region named `memmapped_package://.`; tensor regions aligned (`.h:35-44,55-60`; `.proto:22-31`; writer `:83-87,100-103,112-131`) | Apache-2.0. |
| `tensorflow/cc/saved_model/constants.h` | Official | SavedModel file/dir names: `saved_model.pb` (`:46`), `saved_model.cpb` (`:49`), `saved_model.pbtxt` (`:52`), `variables`/`variables` (`:63,66`), `assets`, `assets.extra` (`:22,25`), `fingerprint.pb` (`:78`), schema version 1 (`:41`), object-graph checkpoint key `_CHECKPOINTABLE_OBJECT_GRAPH` (`:75`) | Apache-2.0. |
| `tensorflow/core/protobuf/fingerprint.proto`, `util/event.proto`, `util/saved_tensor_slice.proto`, `protobuf/saver.proto`, `tools/proto_splitter/chunk.proto` | Official | `FingerprintDef` (u64 hashes 1-5, `uuid=7`); `Event{wall_time=1, step=2, oneof what{file_version=3, graph_def=4, summary=5, ..., meta_graph_def=9}}`; V1 `SavedTensorSlices{meta=1, data=2}`; `SaverDef`; `ChunkMetadata` for chunked big protos | Apache-2.0. |
| TF docs, SavedModel guide https://www.tensorflow.org/guide/saved_model ; checkpoint guide https://www.tensorflow.org/guide/checkpoint ; TFRecord tutorial https://www.tensorflow.org/tutorials/load_data/tfrecord | Official docs | Not fetched in this pass (source code read instead); listed as pointers for Phase B | CC-BY-4.0 (docs). |
| tensorflow/serving `tensorflow_serving/servables/tensorflow/testdata/saved_model_half_plus_two_cpu/00000123/` (https://raw.githubusercontent.com/tensorflow/serving/master/tensorflow_serving/servables/tensorflow/testdata/saved_model_half_plus_two_cpu/00000123/saved_model.pb) | Sample | Real, tiny TF1.14 SavedModel | Apache-2.0 (repo `LICENSE`). |

Not read in this pass: the proto_splitter in-depth guide and `saved_model.cpb` (Riegeli) readers; `tf.train.Example` and
`tf_record.py` writer docs; `tensorflow_hub` module formats; TF `freeze_graph` source.

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| GraphDef `versions.producer` / legacy `version` | all TF | `GraphDef.version=3` deprecated in favour of `versions=4` (`graph.proto`); values are free ints per graph | sample's `GraphDef` was not decoded for versions |
| SavedModel `saved_model_schema_version` = 1 | TF >= 1.x (still 1: `constants.h:41`) | Only one schema version known; TF2 additionally fills `object_graph_def` and writes `fingerprint.pb` (`tf.js:251-269,133-137`) | sample: schema version 1, `tensorflow_version` "1.14.0" (see Inferences) |
| TensorBundle V2 header `version.producer` = 1, `min_consumer` = 0 | TF >= 2016-09-14 (history comment `tensor_bundle.h`: "0: before this field was added; 1: added 2016-09-14") | Version 0 bundles have no header version | sample: header bytes `08 01 1a 02 08 01` = `num_shards=1`, `version{producer=1}` (E4) |
| TensorBundle "V1" (single table file, `SavedTensorSlices`) | TF 0.x/1.x `tf.train.Saver(write_version=V1)` (not confirmed in a source) | No `.index`/`.data-*` split; tensor bytes inline in table values | none |
| Event file `file_version` `brain.Event:1` / `brain.Event:2` | TF | Netron accepts both (`tf.js:322-323`) | none |
| `saved_model.cpb` (chunked) | TF >= 2.1x | Chunked proto + `ChunkMetadata`; `experimental_image_format` is "disabled in OSS" in `save_options.py:207-211` | none; effectively not produced by OSS builds |

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| `saved_model.pb` | `e233fdf986e74feba2329fd68f5fc18ebbde977a35e32080eb81a9a19ce0e02f` | 12107 | SavedModel schema 1, TF 1.14.0 | tensorflow/serving `.../saved_model_half_plus_two_cpu/00000123/saved_model.pb` | Apache-2.0 | TF Serving test-data generator (half_plus_two) |
| `variables/variables.index` | `1cded4ed5eab13961b20ac906f3a72583d5d9fd3996023310c3463583b3b1a62` | 172 | TensorBundle V2, 1 shard | same dir, `variables/variables.index` | Apache-2.0 | same |
| `variables/variables.data-00000-of-00001` | `00185e5097160bd18bab7d6bd641cd1d81a54dd83086d48069d3687b6c71a17a` | 20 | five float32 | same dir, `variables/variables.data-00000-of-00001` | Apache-2.0 | same |
| local samples | - | - | - | `find tests` for `*.pb *.pbtxt *.index *.ckpt* *.meta *.graphdef *tfrecord* saved_model* *.data-0*` found only `tests/data/defines/onnx.pb` (an ONNX schema descriptor, not TF) | - | - |

The three public files total 12.3 KB and are kept only in the scratchpad (`.../scratchpad/tf-samples/`); nothing uploaded. Further small
samples: other directories next to `saved_model_half_plus_two_cpu` in tensorflow/serving (`_mkl`, `_2_versions`; HTTP 200 for their
`saved_model.pb`, not fetched). TF itself can generate more: `tf.saved_model.save`, `tf.train.Checkpoint.write`, `tf.io.write_graph`
(pb/pbtxt), `tf.compat.v1.train.Saver` (`.meta`/V1) with a 2-op model; not run (no framework installed, CPU-only `tensorflow-cpu` would be needed, SKILL §1.6).

## Schema and family
- Schema: **official**, `.proto` (proto2/proto3 files under `tensorflow/core/{framework,protobuf,util}/`), Apache-2.0. Shippable under SKILL §2.4 as
  editable `.proto` sources in `data/proto/` with the descriptor built at build time (as ONNX/OM do), with the Apache NOTICE/attribution. The import closure is large
  (SavedModel -> MetaGraphDef -> GraphDef/NodeDef/AttrValue/TensorProto/FunctionDef/OpDef, `struct.proto`, `saved_object_graph.proto`,
  `trackable_object_graph.proto`, `google.protobuf.Any`, ...); a trimmed subset per artifact is likely enough (see Open questions). Netron's `tf-proto.js` is only a cross-check.
- Netron reader: **yes** (`source/tf.js`, `source/tf-proto.js`, `source/tf-metadata.json`).
- Family (SKILL §4): **"Protobuf graph (+ weights inside or beside)"** for artifacts 1-3, 6, 7; copy `lazy/protobuf` (ONNX). Artifact 4/5 (`.index`) is **none(LevelDB-style table + proto values + companion raw data)** and artifact 8/9 is **none(TFRecord framing)**; for the companion-file set (SavedModel dir, bundle prefix) use the scanner `Claim` pattern ("Companion-file sets"). The closest existing split-weights precedent is ONNX `external_data`.

## Identification
- Magic / signature (E0 = from sources unless stated):
  - TensorBundle `.index` / V1 `.ckpt` (table): **last 8 bytes** `57 fb 80 8b 24 75 47 db` = LE u64 `0xdb4775248b80fb57` (`format.h:89`; Netron `tf.js:199-205,1421-1424`). **Confirmed on the public sample, E4** (see Inferences).
  - `.pb`: no magic. Netron's decision procedure (`tf.js:36-181`): decode only the top-level tags; all field numbers < 8 and no wire type 5 -> candidate. Then structural matches:
    SavedModel = top-level `1` varint (optional) + `2` len, where field 2 matches a MetaGraphDef signature (`:95,105-110`); MetaGraphDef = top-level tags 1..4 all len, with `meta_info_def`/`graph_def`/`saver_def` sub-signatures (`:68-94,112-118`);
    GraphDef = field 1 is a `NodeDef` whose field 1 (name) decodes as text with < 256 whitespace/control chars (`:119-181`); `fingerprint.pb` identified by file name and tags 1,2,3,5 varint + 6 len (`:133-137`).
    Carve-outs: `tfhub_module.pb` of exactly `08 03` (`:38-45`), Caffe2 `predict_net.pb`/`init_net.pb` (`:35-37`), the Keras `SavedMetadata` proto and a MediaPipe `BoxDetectorIndex` (`:102-116`), `override_list.pb` (`:98-100`).
  - `.pbtxt/.prototxt/.pt/.txt` (text): tag names `saved_model_schema_version|meta_graphs` -> SavedModel; `graph_def` -> MetaGraphDef; `node` -> GraphDef; reject if MediaPipe `input_stream`/`output_stream`... or Caffe2 `predict_net`/`init_net` names (`tf.js:13-33,169-185`). Needs the text-protobuf container (TASK-18.2).
  - `.pbmm`: last 8 bytes as LE u64 = directory offset < file length (`tf.js:216-227`); weak (any file passes if its tail is a small number); confirm by decoding the directory proto and finding element `memmapped_package://.` (`:650`).
  - tfevents: file name `events.out.tfevents.*` and first 12 bytes = `u64 length` + masked CRC32C of those 8 bytes (`tf.js:210-214,1595-1631`). Same framing as TFRecord.
  - TFRecord: same 12-byte header check; no magic, no extension rule (`record_writer.h:61-66`).
  - tfjs: `.json` with `modelTopology` and `format == "graph-model"` or `modelTopology.node` array (`tf.js:186-193`); shards by name `group<N>-shard<N>of<N>(.bin)` (`:229-231`). Out of scope.
  - `.data-NNNNN-of-MMMMM` has no content signature at all (raw tensor bytes); it is claimed by name regex `.data-[0-9]{5}-of-[0-9]{5}$` (`tf.js:207`) and must be resolved through its `.index` sibling (`:290-306`).
- Cheap structural checks (<= 4 KiB head, optional tail): for a table file, read the last 48 bytes: bytes 40-47 magic; bytes 0..39 are padded varint64 handles `metaindex_offset, metaindex_size, index_offset, index_size` (`format.h:52,79`; Netron `tf.js:1425-1429`); each handle's `offset+size+5` must be <= `file_length-48`; the index block's values are `(offset,size)` varint pairs (`tf.js:1430-1433`). In the sample the three blocks tile `[0,124)` and the footer is `[124,172)` exactly (E4).
- Distinguish from: LevelDB uses the same footer magic. A TensorBundle match needs checkpoint evidence such as the empty header key and coherent `BundleEntryProto` values or shard relationships. See [the sorted-string table notes](FORMAT-tf-table.md). ONNX/Caffe2/Keras/MediaPipe `.pb` use the tag signatures above. TFLite uses `TFL3` at offset 4. PyTorch checkpoints may start with ZIP `PK` or pickle `\x80`. Paddle `.pbtxt`, Caffe `.prototxt` and MediaPipe `.pbtxt` are distinguished by their text field names.
- Probe design: `.index` -> Rank.MAGIC on the tail 8 bytes (needs a tail probe; the first-4 KiB window does not contain it, so the extension/name plus tail check must be wired in the ident layer); `.pb` -> Rank.STRUCTURE (wire-walk of top-level tags plus a sub-message check as above, never extension alone); `.pbmm` -> Rank.STRUCTURE (tail u64 plus directory decode); `.data-*` -> Rank.EXTENSION (claimed by sibling, scanner `Claim`). Weak signals: name `saved_model.pb`, parent dir containing `variables/`, `.meta` extension, `checkpoint` text file next to `*.index`.

## File map
Only what sources state (not confirmed on bytes, except the three sample files; see Inferences for the E-levels).

**TensorBundle V2 `.index` (table)**: `[data blocks...][metaindex block][index block][footer 48 B]`; each block = contents + 1-byte compression type + u32 CRC (`format.h:92-93`). Block contents: entries `{varint shared, varint non_shared, varint value_len, key suffix, value}` then `u32 restart offsets[]` and a trailing `u32 num_restarts` (Netron `tf.js:1444-1487`). Compression type 0 = none, 1 = Snappy (`tf.js:1454-1459`; `table_builder.cc:178-189`). Keys are tensor names; first key `""` -> `BundleHeaderProto`, others -> `BundleEntryProto` (`tf.js:1312-1314,1385-1387`). Footer: 40 B of padded varint64 handles then magic (`format.cc:54-56`).

**TensorBundle V2 `.data-NNNNN-of-MMMMM`**: a flat concatenation of tensors; each `BundleEntryProto` gives `shard_id`, `offset`, `size` (`tensor_bundle.proto:66-68`) with the shard file name built from the prefix, `shard_id` (5 digits) and `num_shards` (5 digits) (`tf.js:1316-1325`). Alignment padding between tensors if the writer set `data_alignment > 1` (default 1 = dense, `tensor_bundle.h`; `.cc:496-502,573`). `DT_STRING` tensors: `[varint64 len]*N, u32 masked crc of lengths, string bytes` (`.cc:339-395`); DT_VARIANT has a similar variant layout (`.cc:397-445`). Partitioned (sliced) variables: the full-tensor entry has `slices` and ignores shard/offset/size; each slice has its own entry under an encoded key (`tensor_bundle.proto:73-80`; `tensor_bundle.h` writer comment). Endianness of tensor bytes is set by the header (`BundleHeaderProto.endianness`).

**SavedModel directory**: `saved_model.pb` | `saved_model.pbtxt` | (`saved_model.cpb`) ; `fingerprint.pb`; `variables/variables.index` + `variables/variables.data-*`; `assets/`; `assets.extra/`; `keras_metadata.pb` (Keras); `debug/` (`constants.h:22-78`; Netron resolves `variables/variables.index` only when exactly one meta graph has a non-empty `object_graph_def`, `tf.js:258-270`). Variables are matched to graph nodes by name via `VarHandleOp`/restore ops (V1) or via the `_CHECKPOINTABLE_OBJECT_GRAPH` entry (V2, `constants.h:75`) - Phase B must confirm how names map.

**`.pbmm`**: `[regions...][MemmappedFileSystemDirectory proto][u64 LE directory offset]`; the root GraphDef region is `memmapped_package://.`; a zero `length` is derived by Netron from the next region's offset (`tf.js:640-648`, heuristic; unconfirmed); tensor regions aligned for `ImmutableConst` (`memmapped_file_system.h:40-43`).

**Frozen `.pb`**: one `GraphDef`; weights are `Const` nodes whose `value` attr holds a `TensorProto` (`tensor_content` bytes, or typed `*_val` lists, `tensor.proto:54-75`), so tensor data lives inside the protobuf (opaque bytes field within the message). Single protobuf messages are limited to 2 GiB (general protobuf limit; the reason `.cpb` chunking exists; not checked in a source).

## Structures
Deferred to Phase B. Field numbers are in Sources (official `.proto`). The three artifact-specific layouts (table block, TFRecord frame, pbmm footer) are given in File map and Identification with citations. TFRecord frame: `u64 LE length` (`record_writer.h:61`), masked CRC32C (CRC32C Castagnoli, `crc32c::Value`, then rotate-right 15 plus `0xa282ead8`, `crc32c.h:56-59`) over those 8 bytes, data, masked CRC32C over data (`:62-64`). Endianness of the u64/u32 (little) is stated by Netron's reader (`tf.js:1639-1645`, `getBigUint64(0, true)`) and by `EncodeFixed32` usage; not stated in the header comment.

## Tensors
- **Metadata**: `dtype` (enum) + `TensorShapeProto` in (a) `BundleEntryProto.dtype/shape` (bundle), (b) `TensorProto.dtype/tensor_shape` in a `Const` node attr (frozen graph), (c) `SavedSliceMeta{name,shape,type,slice}` (V1, `saved_tensor_slice.proto:50-61`). Variable tensors in a SavedModel graph are `VarHandleOp` nodes with `dtype`/`shape` attrs and no data; the data is in the bundle.
- **Data**: bundle `.data-*` at `offset,size` in shard `shard_id` (relative to the shard file start), CRC32C masked in the entry (`tensor_bundle.proto:70-71`); frozen graph in `tensor_content`; pbmm in aligned regions of the same file.
- **dtype registry mapping** (decision-2; enum from `types.proto:31-72`): `DT_FLOAT`->F32, `DT_DOUBLE`->F64, `DT_HALF`->F16, `DT_BFLOAT16`->BF16, `DT_INT8/16/32/64`, `DT_UINT8/16/32/64`, `DT_BOOL`, `DT_COMPLEX64/128`; **quantised types** `DT_QINT8/QUINT8/QINT32/QINT16/QUINT16` (storage ints; the scale/zero point is not in the tensor, it is separate min/max tensors in the graph: not confirmed in a source); newer low-bit/float8 types `DT_FLOAT8_E5M2(24)`, `E4M3FN(25)`, `E4M3FNUZ(26)`, `E4M3B11FNUZ(27)`, `E5M2FNUZ(28)`, `INT4(29)`, `UINT4(30)`, `INT2(31)`, `UINT2(32)`, `FLOAT4_E2M1FN(33)`, `FLOAT8_E8M0FNU(34)`; non-numeric: `DT_STRING` (variable-length, see above), `DT_RESOURCE`, `DT_VARIANT`; `DT_INVALID` and `_REF` variants (101+).
- Packed layouts: INT4/UINT4/INT2 packing in bundle data is not documented in what was read (open question).

## Graph
- Node record: `NodeDef{name, op (string), input[] (names), device, attr map<string,AttrValue>}` (`node_def.proto:33-80`). Edges are **names**: `input` entries are `node`, `node:port`, or `^node` (control dependency; the `^` form is from TF convention, not read in this pass). Ordered inputs; op type is a free string (no enum), looked up in an op registry (Netron `tf-metadata.json`).
- Graph I/O: no explicit input/output list in a plain `GraphDef` (placeholders / dangling outputs); `SignatureDef` in `MetaGraphDef.signature_def` gives named input/output `TensorInfo` (`meta_graph.proto:102`) for SavedModel.
- Subgraphs / control flow: `GraphDef.library` = `FunctionDefLibrary` of `FunctionDef` (`graph.proto`, `function.proto:43-67`) referenced by name from nodes (`PartitionedCall`, `StatefulPartitionedCall`, functional `If`/`While`/`StatelessWhile`, Netron `tf.js:1658-1680`). TF1 graphs use dataflow control ops `Switch/Merge/Enter/Exit/NextIteration` inside one graph. **Decision-3 friction: two control-flow styles in one format; functions referenced by name through attrs.**
- `MetaGraphDef.collection_def` (variables, trainable_variables, asset filepaths, ...) and `saver_def` link variable nodes to checkpoint save/restore ops.

## Provenance metadata
`MetaInfoDef.tensorflow_version` (field 5), `tensorflow_git_version` (6), `meta_graph_version` (1), `tags` (4, e.g. "serve"), `stripped_default_attrs` (7) (`meta_graph.proto:53-83`); `GraphDef.versions{producer,min_consumer}`; `BundleHeaderProto.version`; `FingerprintDef` hashes + `uuid` (`fingerprint.proto`); Event `wall_time`, `file_version`. Sample: `tags=["serve"]`, `tensorflow_version="1.14.0"` (E3, see Inferences).

## Companion files and dependencies
- **SavedModel** is a directory (companion-file set): `saved_model.pb` finds `variables/variables.index` by fixed relative path (`tf.js:262`); the `.index` finds `.data-NNNNN-of-MMMMM` shards by name `<prefix>.data-%05d-of-%05d` with `num_shards` from the header (`tf.js:1316-1325`). Opening a lone `.data-*` file requires finding `<prefix>.index` or `<prefix>.ckpt` (`tf.js:290-306`).
- **Containers pparse lacks**: protobuf **text** (artifact 7) -> existing TASK-18.2; the **LevelDB-style table with Snappy blocks** (artifact 4/5) -> TASK-18.6 (created this pass); **TFRecord framing** (artifact 8/9) -> TASK-18.7 (created this pass); **Snappy** codec: not in pparse (no hit in `src`), tracked under codec plugins TASK-7 (not edited here). Riegeli (`saved_model.cpb`): not needed in OSS builds (see Versions); not tasked.
- Frozen GraphDef weights are `tensor_content` bytes inside protobuf: needs the protobuf state machine to expose the byte range of a `bytes` field as a tensor data region (decision-1/2 friction below).
- Siblings, no task created: **TensorFlow.js** (`model.json` + shards), `saved_model.cpb`/Riegeli, TFLite and Keras are separate tasks.

## Schemas
`data/proto/tf/`: 21 unchanged `.proto` files of tensorflow/tensorflow v2.22.0 (Apache-2.0), the import closure of `SavedModel`,
`FingerprintDef` and `MemmappedFileSystemDirectory`; `build.sh` renders `tf.pb` (27 KB). Checkpoint messages are in `tf_checkpoint.proto`.

## pparse parser
`lazy/tf` finds out which message a file holds and hands the same bytes to `lazy/protobuf` (with the schema) or `lazy/protobuf_text`;
`view/tf.py` (`Tf`) gives one shape for all of them. CLI: `pparse tf view PATH` (a file or a SavedModel directory). Lab: `tests/labs/tf`.

| Artifact | Read by |
| --- | --- |
| GraphDef, MetaGraphDef, SavedModel (binary, text), `fingerprint.pb`, `.pbmm` | `lazy/tf`, `view/tf.py` |
| `.index` with its shards, V1 `.ckpt` | `lazy/tf_table`, `view/tf_checkpoint.py` ([FORMAT-tf-table.md](FORMAT-tf-table.md)); `Tf.variables()` opens the one beside a SavedModel or `.meta` |
| event files, TFRecord | `lazy/tfrecord` ([FORMAT-tfrecord.md](FORMAT-tfrecord.md)) |

Settled on 2026-12-22 (TensorFlow 2.22.1 as oracle, `tests/data/tf/*.oracle.json`):
- **Probe**: protobuf has no signature, so the fields decide. GraphDef: every whole or cut `node` has a plausible name and op, and its
  attributes are map entries. MetaGraphDef: `meta_info_def` with an `OpList` or a version string, or a `graph_def` that passes the
  graph test. SavedModel: a schema version, then a MetaGraphDef. The rules hold when the head ends inside any field.
- **Nodes, functions, constants and signatures** equal TensorFlow's for a frozen graph (binary and text), a TF1 `.meta` and a TF2
  SavedModel. Values come from `tensor_content` or the typed lists.
- **Short lists**: `TensorProto` drops a repeated tail, so the last value fills up the tensor; none at all means zeros.
- `half_val` holds raw 16-bit patterns for F16 and BF16. Complex values are pairs. Negative int32 values are 10-byte varints.
- **Inputs**: `node`, `node:port`, `^node` (control), and in function bodies `node:output:port`. A plain GraphDef lists no inputs or
  outputs: the view reports placeholders and nodes nobody uses.
- **TF2 names (E5)**: the checkpoint's `_CHECKPOINTABLE_OBJECT_GRAPH` string is a `TrackableObjectGraph`; its attributes link a
  `checkpoint_key` such as `w/.ATTRIBUTES/VARIABLE_VALUE` to the variable's `full_name`.
- **`.pbmm`** (source only, fixture written after `memmapped_file_system_writer.cc`): the last u64 is the directory's offset; an
  `ImmutableConst` node names its region. Regions without a length reach to the next one.
- SavedModels are not grouped by the scanner: a claim sees one directory, and the variables are in a subdirectory.

## Inferences
Evidence ladder per SKILL §3. All on the public tensorflow/serving `half_plus_two_cpu` sample (sha256 in Samples).

| Claim | Evidence | Counter-evidence checked |
| --- | --- | --- |
| `variables.index` ends with the 8-byte magic `57 fb 80 8b 24 75 47 db` (LE `0xdb4775248b80fb57`) | E4 (matches `format.h:89` and Netron `tf.js:201`) | none |
| Footer handles decode to `metaindex(92,8)` and `index(105,14)`; blocks tile the file: data block `[0,87)`+5-byte trailer = `[0,92)`, metaindex `[92,100)`+5 = `[92,105)`, index block `[105,119)`+5 = `[105,124)`, footer `[124,172)` = end of file | E4 (offset+size spans tile the file with no gaps; bytes 0 to 172 all accounted) | script `scratchpad/tfidx.py` decoded it; metaindex block itself not decoded (empty, 8 bytes) |
| The data block has compression byte 1 (**Snappy**). Its little-endian masked CRC32C is `0x1d3eda03`, and the decoded-length prefix is `0x64` = 100. The block contains six entries, `""`, `a`, `a2`, `b`, `c`, `c2`, and one restart. | E3 (stored CRC matches, decoded length equals the Snappy preamble, and entries end at the restart array) | [TF table Phase B](FORMAT-tf-table.md#file-map) verified the historical sample and compared it with the raw blocks emitted by TensorFlow 2.22.0. |
| `""` entry = `08 01 1a 02 08 01` = `BundleHeaderProto{num_shards=1, version{producer=1}}`; entry `a` = `08 01 12 00 28 04 35 ...` = `{dtype=DT_FLOAT(1), shape=[] , size=4, crc32c}`; `a2` adds `20 04` = offset 4 | E5 (published `tensor_bundle.proto` field numbers/types decode cleanly, all lengths consistent) | `endianness` absent = LITTLE default |
| `variables.data-00000-of-00001` is 20 bytes = five float32 `0.5, 0.5, 2.0, 3.0, 3.0` at offsets 0,4,8,12,16 for keys `a,a2,b,c,c2` | E4 (size = sum of entry `size` fields; offsets monotone and tile the file) | float values plausible for "half plus two" (E1) |
| `saved_model.pb` is a `SavedModel`: top-level `f1 varint 1` (schema version), `f2 len 12102` (one `MetaGraphDef`), file ends exactly after it; MetaGraphDef has fields 1 (len 1684), 2 (9034), 3 (60), 4 x5, 5 x5 | E5 (wire parse of the whole file consistent, field numbers per `saved_model.proto`/`meta_graph.proto`) | script `scratchpad/pbwalk.py`; deeper levels not decoded |
| `MetaInfoDef` strings: tags `"serve"`, `tensorflow_version` `"1.14.0"` | E3 (ASCII strings at the field positions of `meta_graph.proto:69,74`; not individually decoded) | |
| Signature names (`serving_default`, `classify_x_to_y`, `regress_x_to_y`, ...) and method names `tensorflow/serving/{predict,classify,regress}` present in field 5 | E3 | |

Negative findings: no `object_graph_def` (field 7) in this TF1.14 sample, so it does not exercise the TF2 object-graph path; no `keras_metadata.pb`, no `fingerprint.pb`, no `assets/`.
`mmap`, `.meta`, frozen `.pb` and text forms: not fingerprinted. See [TFRecord](FORMAT-tfrecord.md) for the public and generated event fixtures.

## Open questions / next session
1. `.pbmm`: no file from TensorFlow's own converter was available (a C++ tool that is not in the wheel).
2. Values of `RESOURCE`, `VARIANT` and the 4-bit and 8-bit float types are listed but not decoded.
3. `saved_model.cpb` (chunked, Riegeli) is not read; the open-source builds do not write it.
4. The `SavedObjectGraph` (field 7 of MetaGraphDef) is parsed but has no view of its own.
5. TensorFlow.js (`model.json` and shards) has no parser and no task.

## Test vectors
- `saved_model.pb` of `half_plus_two_cpu` (12,107 B): 74 nodes, 94 edges, 27 constants, 5 signatures, TensorFlow 1.14.0; 100 % of bytes.
- `variables.index` (172 B): see [FORMAT-tf-table.md](FORMAT-tf-table.md); data file: five F32 scalars at 0, 4, 8, 12, 16.
- Ten more public files from tensorflow/tensorflow v2.22.0 (list in `tests/labs/tf/README.md`): no parse or graph errors, every
  constant decodes, 100 % of bytes.
- `tests/data/tf/frozen.pb` (2,800 B): 35 nodes, 27 edges, 23 constants, 90 bytes of tensor data.
