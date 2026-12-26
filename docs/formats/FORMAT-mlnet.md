# FORMAT: ML.NET

Status: archive, component headers, schema, tensors, and pipeline graph
Updated: 2026-12-15
Producers: ML.NET `MLContext.Model.Save`, older model repositories, Model Builder
Extensions: `.zip`, `.mlnet`, `.idv` and repository member `Model.key`
Beads: `yannt-gyz`

ML.NET saves a ZIP repository of independently versioned component streams.
Each component has a `Model.key` and may have child components, a training
schema, or named side streams. Windows-written archives use literal
backslashes in ZIP member names. The parser retains the original names and
uses slash-separated paths for component lookup. TensorFlow and ONNX data can
appear inside length-prefixed side streams.

## Sources and versions

| Source | Authority and license | Layout evidence | Accessed |
| --- | --- | --- | --- |
| [Microsoft ML.NET e33e0ef](https://github.com/dotnet/machinelearning/tree/e33e0efa061695b15a7380a964040ed74efebb4d) | Official, MIT | `ModelHeader.cs`, repository entry names, BinaryWriter fields, `TransformerChain.cs`, concatenation and prediction ports, linear and FastTree record readers and writers | 2026-12-15 |
| ML.NET e33e0ef component sources | Official, MIT | `FastTree.cs`, `InternalRegressionTree.cs`, `InternalQuantileRegressionTree.cs`, per-family version constants (`FastTreeClassification.cs`, `FastTreeRanking.cs`, `FastTreeTweedie.cs`, `RandomForestClassification.cs`, `RandomForestRegression.cs`); `NormalizeColumnDbl.cs` `AffineNormSerializationUtils`, `Normalizer.cs` `SaveModel`/`LoadType`; `ValueToKeyMappingTransformer.cs` and `...Impl.cs` term maps; `ImageLoader.cs`, `ImageResizer.cs`, `ImagePixelExtractor.cs`, `OnnxTransform.cs` | 2026-12-23 |
| [IDV specification](https://github.com/dotnet/machinelearning/blob/e33e0efa061695b15a7380a964040ed74efebb4d/docs/code/IdvFileFormat.md) | Official, MIT | DataView header, column TOC, codec descriptors, metadata and data-block indexes | 2026-12-15 |
| [Netron ML.NET reader](https://github.com/lutzroeder/netron/blob/main/source/mlnet.js) | Independent reader, MIT | Component catalog, repository paths, IDV codecs and recorded layouts | 2026-12-15 |
| [Microsoft ML.NET samples](https://github.com/dotnet/machinelearning-samples) | Public repository | Iris, SDCA, FastTree, FastTreeTweedie, TaxiFare and TinyYolo model files used by the local oracle | 2026-12-15, 2026-12-23 |

The repository has no separate whole-file version. `TrainingInfo/Version.txt`
provides the producer's product version. Each `Model.key` has separate header
and component written/readable versions. The header reader understands
0x00010001 and 0x00010002, including the assembly-name fields introduced in
0x00010002. It preserves the shared header fields for a newer written version
whose readable version fits. IDV uses a distinct four-part version. The
column TOC decoder supports 1.1.1.4 through 1.1.1.6, with 1.1.1.6 confirmed
on the public schema members.

There is no general component schema to ship. The ZIP parser supplies the
entry and extraction machinery. Handwritten states implement the verified
version-specific .NET BinaryWriter layouts.

## Identification

- ZIP magic plus a central directory containing `TransformerChain/Model.key`,
  `Predictor/Model.key`, or `DataLoaderModel/Model.key` gives a structural
  ML.NET match. A partial ZIP can match on the version-member and model
  path evidence. The `.mlnet` suffix alone is weak evidence. Generic `.zip`
  remains available for other archives.
- `ML\0MODEL` at byte 0 identifies a component, and the probe reports the
  header version when the written-version field is present. The reader
  verifies `LEDOM\0LM` at the declared tail offset.
- `CML\0DVB\0` at byte 0 identifies IDV, and the probe reports its version.
  The tail is the byte-reversed magic. Both fixed signatures were confirmed
  on the public samples (E4).

## Repository file map

Public Iris, 4,513 bytes, has the following outer ZIP layout (E4).

| Offset | Length | Region |
| ---: | ---: | --- |
| 0 | 3,337 | 13 local ZIP entries, including producer version, nine Model.key streams, two IDV schemas and a vocabulary text side stream |
| 3,337 | 1,154 | ZIP central directory |
| 4,491 | 22 | ZIP end of central directory |

The wrapper records payload spans in compressed archive coordinates. It
counts local headers and recognized entries as mapped, and labels unhandled
side streams and the directory/footer opaque in the tree. ZIP entry
timestamps remain in the ZIP metadata. Constituent streams report their own
coverage in uncompressed, extraction-relative coordinates. Mapping a ZIP
member does not imply that every byte of its body was decoded.

## Model.key structures

All numeric fields use little-endian encoding. Microsoft’s header reader
and the three sample archives agree on these fields and extent relationships
(E4–E5).

| Offset | Width | Field |
| ---: | ---: | --- |
| 0 | 8 | `ML\0MODEL` |
| 8 | 8 | Header written and readable versions, u32 each |
| 16 | 48 | Six i64 values giving model block, string table, and string character offsets and sizes |
| 64 | 16 | Model signature and u32 written/readable component versions |
| 80 | 48 | Primary and alternate 24-byte loader signatures |
| 128 | 16 | i64 tail offset and limit |
| 144 | 12 | i64 assembly name offset and u32 byte length, from header v1.2 |
| 144 or 156 | To 256 | Reserved header bytes |
| 256 | Declared model size | Component block |
| End of model block | Declared string table size, if present | Cumulative UTF-16LE byte limits, i64 each |
| End of string table | Declared character size | UTF-16LE character bytes |
| End of previous region | Declared assembly name size, if present | UTF-16LE loader assembly name |
| Tail | 8 | `LEDOM\0LM`, with limit equal to tail plus 8 |
| Limit | Remaining bytes | Opaque trailer, if present |

String IDs are i32 indices, with -1 in nullable fields. Nonempty real tables
occur in the Iris and SDCA transforms. The cumulative offsets are monotone,
even, and terminate exactly at the declared character length. Zero-filled
reserved bytes are marked as padding. Nonzero reserved bytes stay opaque.
The loader name, component versions, producer version, and assembly name
remain available as provenance. The parser never loads the named assembly.

## Tensors and component bodies

- **Linear regression and related linear predictors.** The body starts with
  F32 width, scalar bias, logical feature count, counted i32 index array and
  counted F32 weights. Dense records have no indices. SDCA has 11 F32
  weights in a 64-byte block (E5). Sparse access preserves the encoded
  indices and exposes a dense NumPy view on request.
- **Multiclass linear.** After F32 width, feature count and class count
  come a bias per class, counted CSR row starts, counted column indices,
  and counted F32 weights in row order. Iris has 3 classes, 4 features,
  3 biases, no CSR indices, and 12 weights in an 84-byte block (E5).
  A synthetic CSR fixture verifies reconstruction and validates index
  ranges and row boundaries when materialized.
- **Tree ensembles.** FastTree regression, binary, ranking and Tweedie, and
  FastForest binary and regression, share one layout from the version that
  added default values (`VerDefaultValueSerialized`) up to the version that
  added categorical splits. Those constants differ per family: regression, binary
  and ranking 1.4–1.5, Tweedie 1.2–1.3, FastForest 1.5–1.6. The categorical
  arrays are present only at the newest version. Tree kind 2
  (`InternalQuantileRegressionTree`, FastForest) appends counted F64
  `label_distribution` and `instance_weights`. FastForest regression
  appends a bool byte and an i32 quantile sample count after the ensemble.
  Older versions remain opaque. Public Tweedie (1.3), ranking (1.5,
  termlookup) and FastForest binary (1.6, keep-model) records tile exactly.
- **FastTree regression v1.5.** After F32 width and tree count, each
  regression tree carries a type byte, leaf count, maximum output,
  weight, and counted arrays. Arrays include I32 child and split indices,
  categorical split metadata, U32 thresholds, F32 raw and default
  thresholds, and F64 leaf values and training statistics. The ensemble
  ends with an F64 bias, two string IDs and a feature count. The 100-tree
  public record tiles exactly to its declared end (E5).
- **Normalizers.** `Normalizer` v1.1/v1.2 bodies hold column pairs and then one
  input type per column. In v1.1 that is a bool vector flag, an i32 size and a u8
  kind; in v1.2 it is a bool, a u8 kind and, for vectors, counted dimensions. The
  kind is R4 (9) or R8 (10). Each
  column function is a submodel. `AffineNormExec` v1.2/v1.3 holds an i32 width, the
  feature count, a morph count (-1 dense) with that many indices, counted scales
  and counted offsets (0 when all zero). Sparse normalizers keep `indices` as their own
  tensor, because unlisted features pass through unchanged and are not
  zero-filled. In v1.3 scales multiply; in v1.2 they divide. All 7 public affine
  normalizers (66,702 rows) match their `AffineNormalizer.txt` side streams.
- **Term maps.** `TermManager` holds an i32 map count. In v1.2 each map
  starts with a type byte; in v1.1 every map is text. A text map holds a count
  and string IDs, and its terms are exposed as `attributes.term_maps[i].terms`.
  A codec map holds an IDV codec descriptor, a count and the value block. Only
  fixed-width codecs are self-delimiting here, so they become `terms_<i>`
  tensors and any other codec ends the decode with an opaque tail. All 7
  public vocabularies match their `Terms.txt` side streams.
- **Image and ONNX transforms.** `ImageLoaderTransform` holds column pairs,
  a nullable image-folder string, and (v1.3) an image-type flag.
  `ImageScalerTransform` v1.3 holds, per column, the width, height, resizing kind
  and anchor. `ImagePixelExtractor` v1.2/v1.3 holds, per column, a color-bit byte,
  an order byte (v1.3 only), a float-output flag, F32 offset and scale, and an
  interleave flag. `OnnxTransform` v1.2/v1.3 holds counted input and output
  names, custom shapes and (v1.3) a recursion limit. The model itself is the
  `OnnxModel` side stream. The 2019 TinyYolo sample (v1.2) has no
  custom-shape count. The source always writes one, so the body is read only
  while bytes remain (`custom_shapes_written: false`).
- **Other component bodies.** The header supplies an exact range. Unhandled
  loader versions and unhandled body tails remain named opaque spans.

Typed arrays hold unloaded byte nodes. Their data offsets are relative to
the `Model.key` extraction. Sparse-array descriptors record stored bytes
and logical shape. Distinct submodel paths keep their own tensor identities.

## Graph and schemas

`TransformerChain` v1.1 stores an i32 count and one i32 scope per child.
Each corresponding repository path is `Transform_NNN/Model.key`. The
view retains nested ordered chains and scopes. Verified copying,
concatenation v1.3, key/value, and regression/multiclass prediction
transformers expose their column names. Concatenation keeps aliases and
source order. Prediction wrappers retain the nested `Model/Model.key`
reference, while trained parameters remain in their own component.
The graph resolves inputs to the preceding version of a column and tracks
rewrites as new tensor identities. It reports unresolved inputs when a
schema is present. Graph outputs are the terminal columns the parser can
derive from verified operations. Opaque components retain their place in
the pipeline.

IDV schema members store a 256-byte header, optional data/metadata regions,
a column table of contents, and the tail signature. The column TOC stores
length-prefixed UTF-8 names and codec descriptors, compression, rows per
block, lookup offsets and metadata TOC offsets. The reader exposes common
scalar types, vector dimensions and `Key2` cardinality. Unknown codec
parameters remain bounded opaque ranges.

Since yannt-b2m the data area is mapped too (`IdvFileFormat.md`, `Codecs.cs`,
`CodecFactory.cs` and `BinarySaver.cs` at e33e0ef):

- **Lookup table:** `ceil(rows / rows_per_block)` entries of i64 block offset,
  i32 stored length and i32 uncompressed length. Each column keeps them as
  `blocks`.
- **Metadata TOC:** LEB128 count, then per item the kind, a codec descriptor,
  the compression byte, an i64 offset and a LEB128 length. It has no
  uncompressed length, so the reader inflates up to 1 MiB. Items are decoded
  while parsing into the column's `metadata`, for example `SlotNames`,
  `KeyValues`, `IsNormalized` and `CategoricalSlotRanges`. A bad item becomes
  `None`, with a message in the column's `issues`.
- **Blocks:** compression 0 (none), 1 (raw DEFLATE) or 2 (zlib). Row blocks
  are not decoded while parsing. `Mlnet.idv_values(path, column)` inflates
  and decodes one column on request.
- **Codecs:**
  - Packed little-endian values: integers, `Single`/`Double`, and
    `TimeSpan`/`DateTime` as i64 ticks. `Key2` uses its inner codec.
    `DataViewRowId` is two u64.
  - `Boolean`: one bit per value. `DvBool`: 2 bits per value, NA is 2.
  - `DateTimeOffset`/`DvDateTimeZone`: all i16 minute offsets, then all i64
    ticks.
  - `TextSpan`: count, end boundaries in **UTF-16 units** (high bit marks a
    missing value), then one UTF-8 string.
  - `VBuffer`: vector count, the fixed length or 0 followed by the lengths,
    active counts (-1 dense), the index count, the indices, then every
    active value in one inner-codec stream.
  - The old `Key` codec is not decoded.
- **Coverage:** holes left between the header and the TOC stay
  `unclassified IDV data` (opaque).

Evidence: E4/E5. `datatypes.idv` (ML.NET test data, v1.1.1.5, 5 rows of
every primitive codec, NA sentinels) and termlookup's `DefaultMap.idv`
(5-row term map) decode completely, with every block's used bytes equal to
its uncompressed length. Their files, and the metadata-bearing
`TrainSchema` members of Iris, SDCA, FastTree, FastTreeTweedie and
TaxiFare, are 100% mapped. Archive members whose names end in `.idv` are
now parsed as IDV.

## Embedded files and dependencies

No external companions are required by the repository. `OnnxModel` and
`TFModel` begin with signed little-endian i32 byte lengths and expose the
following payloads as separate child extractions. The scanner delegates
ONNX to its model parser and TensorFlow GraphDef to the generic protobuf
reader. The 95 MB Model Builder sample was fingerprinted in Phase A only.
Its TFModel declared 102,626,672 payload bytes in a 102,626,676-byte member
(E3). Automated scanner tests use compact framed payloads instead of this
large archive.

## Test vectors

The [lab oracle](../../tests/labs/mlnet/README.md) checks full public model
archives with ZIP and struct alone. The coverage below is for the outer
archive, with recognized component members counted as mapped.

| Sample | Size and SHA-256 | Verified contents | Outer coverage |
| --- | --- | --- | --- |
| IrisClassificationModel.zip | 4,513 B, `35d0da9dd368fb304ba62e8aaa4fda2bf1b955d2a8994cd851b2601621919bf2` | 3 root chain children, nested transforms, 5 input columns, F32 weights `[3,4]` and bias `[3]` | 3,284 / 4,513 (72.77%) |
| SDCAModel.zip | 3,583 B, `847f9654ae174bd071487a9f99f846d123daa2dd9998da60dd2ecdee8353b62b` | Nested chains, 15 training schema columns, linear F32 weights `[11]` and scalar bias | 2,697 / 3,583 (75.27%) |
| FastTreeModel.zip | 78,254 B, `8286f7f531f6fb0658120467d4aafe00baedffaa6df003f2e9d5cc1d75ca9060` | 100 regression trees and a 106,128-byte component model block | 77,368 / 78,254 (98.87%) |

| datatypes.idv (optional) | 809 B, `a2563d3fbf35ef732bb935b2841762b828ca808806d2354f8361547b7b2e4106` | 9 columns x 5 rows, DvBool/SByte/.../TextSpan, decoded with `idv_values` | 809 / 809 |
| termlookup.zip (optional) | 38,180 B (ML.NET backcompat) | `DefaultMap.idv`: Term `Bad..Perfect`, Value `0..4`; FastTree ranker v1.5, 100 trees; I32 term map of 27 | not measured |
| keep-model.zip (optional) | 33,515 B, `4645cdc78db136ccdf79a83105092ff72239758f9fd22d0ba53166a889333794` | FastForest binary v1.6, 100 quantile trees | not measured |
| ap_with_norm.zip (optional) | 2,790 B, `6ecdd9ab842a4b655a10f5bde8a9cd6087cf89873637fed1d6b02fcaf14727ed` | AffineNormExec v1.3, 9 features, zero offsets | not measured |
| ngram.zip (optional) | 279,061 B, `ce3a02137e89f9c6f23e48b9b021a1d5342f95e70dc6f3ce8120b17fcdc83dfb` | 3,941-term text map, 247-term F32 map | not measured |
| FastTreeTweedieModel.zip (optional) | 77,724 B, `82a51590d292fedb1c787439a419852d7a8b51933d80c51f0c5bb6363e0a326b` | FastTree Tweedie v1.3, 100 trees | not measured |
| TaxiFareModel.zip (optional) | 11,836 B, `298fde2c1a7ba0b558ea2dd372b52317ac799ad4140926eaf6e32cb8d3475b0b` | Normalizer v1.2, 3 affine column functions, 3 text term maps | not measured |
| TinyYoloModel.zip (optional) | 58,920,104 B, `549603ba98c90a297d2d6eb63633c38fa08a3fc17bc8cb3a0ea4fc3913c7f19f` | Image load, resize 416x416 Fill/Center, RGB planar float extraction, ONNX `image` -> `grid` | not measured |

The independent oracle compares the Iris biases and weights, SDCA weights,
every tree's leaf array (and nonempty quantile label distribution) in all
four tree ensembles, affine scales and offsets, and fixed-width term maps by SHA-256. The first FastTree leaf array
has 20 F64 values and hash
`03d944887cd1cf43f64f77985e3a9f403d57674303d972b6b68c2766a364793b`.

## Open questions

- Still opaque in the public samples (yannt-fwm follow-up): `NgramTransform` (69,542 B of n-gram pools),
  `TextLoader`, `PipeDataLoader`, `PlattCaliExec`, `NormalizeTransform` v1.3 (legacy wrapper),
  `KeyToVectorTransform`, `LinearModelStats`, `TokenizeTextTransform`, `NgramHashTransform`,
  `ConvertTransform`, `DropColumnsTransform`, `TermLookupTransform` and `ConcatTransform` v1.2: each
  small (12–516 B) except the n-gram pools. Affine (kind 1) trees, older tree-family versions,
  non-fixed codec term maps, and `BinNormExec`/`CdfNormalizeFunction` have no public sample.
- IDV (yannt-b2m): v1.1.1.3 slot-name TOC fields and the old `Key` codec
  parameters are not read. No producer sample with compression 0 or 2, or
  with a `DataViewRowId`/`DateTimeOffset`/sparse `VBuffer` column, was found.
  Those are tested only on fixtures written from `Codecs.cs`.
- The environment lacks the .NET SDK and access to the Docker daemon.
  Direct ML.NET re-export and runtime value comparison remain unverified.
  The three Microsoft-produced models were checked against the published
  source layout through a separate local byte oracle.

## Usage

Run `pparse mlnet view --print PATH` for the archive or component tree. In
the interactive breakpoint use `obj.graph()`, `obj.schemas()`,
`obj.metadata()`, or `obj.tensors()`. Tensor lookup keys have the form
`component/path/Model.key:weights`.
