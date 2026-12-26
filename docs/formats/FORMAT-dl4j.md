# FORMAT: dl4j

Status: tensors   Updated: 2026-12-14
(identified = Phase A sources + a fingerprint check of four tiny public samples, first/last 4 KiB only; no full byte-level confirmation)
Blocked: none
Producer(s): Deeplearning4j `ModelSerializer.writeModel` (Java; MultiLayerNetwork and ComputationGraph)   Extensions: `.zip` in practice (no suffix enforced by the writer); members `configuration.json`, `coefficients.bin`, `updaterState.bin`   Backlog: TASK-31

Resolution of the task name: "dl4j" is the Deeplearning4j model zip written by
`ModelSerializer`: a plain zip holding `configuration.json` (Jackson JSON network
config), `coefficients.bin` (the flat parameter vector as an ND4J array) and optionally
`updaterState.bin` (optimizer state, same ND4J array encoding), plus rare extras. Two
statements in `ident/extensions.py` do not match the sources read here:
(a) the note "Protobuf based .zip files with binary and JSON" - no protobuf is involved;
the binary members are Java `DataOutputStream` (big-endian) streams of ND4J arrays and the
JSON is Jackson output (ModelSerializer.java:225-226, 280; Nd4j.java:2764-2774);
(b) the extensions `['.json', '.bin']` name the *member* files, not the artifact; a real
sample is a `.zip` (Netron's test models are `*.zip`, `test/models.json:1845-1870`). The
`.json` / `.bin` extensions are very generic, so identification must go through the zip
member names and the ND4J header, not the extension. The same ND4J array encoding also
appears as stand-alone `.bin` files (`Nd4j.saveBinary`, Nd4j.java:2781-2788).

Priority note: Phase A: status=identified schema=none netron=yes samples=public blockers=none family=Companion-file sets (zip members) effort=M

## Sources
Access date for all: 2026-12-04. Upstream = `https://raw.githubusercontent.com/deeplearning4j/deeplearning4j/master/...` (GitHub; `eclipse/deeplearning4j` is the link in `ident/extensions.py`). Upstream license: Apache-2.0 (header at ModelSerializer.java:6-8). Line numbers below refer to the files as fetched on the access date from `master` (commit not recorded).

| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| Netron `source/dl4j.js` (local checkout dd82f5d) | RE reader, marked "Experimental" (line 2) | Match by member name: `configuration.json` with top-level `confs` or `vertices` (dl4j.js:10-14); `coefficients.bin` with signature `00 07 "JAVACPP"` (15-20). ND4J array header reader (333-385). Graph build from `vertices`/`vertexInputs`/`networkInputs`/`networkOutputs` (83-125) or `confs` list (127-140). Uses `reader('binary.big-endian')` (37, 45). | MIT. Reads the legacy (INT shape) ND4J header only: rejects shape header type other than `INT` (357-359) and data type other than INT/FLOAT/DOUBLE (370-378). Does not read tensor data, only checks it fits (381-383). |
| Netron `source/dl4j-metadata.json` | RE | 15 layer-type entries (BatchNormalization, Convolution, Dense, ...). | Partial display metadata, not an op registry. |
| Netron `test/models.json:1845-1870` | pointer | Four public sample zips (see Samples), issue https://github.com/lutzroeder/netron/issues/303 | MIT |
| Upstream `deeplearning4j-nn/.../org/deeplearning4j/util/ModelSerializer.java` | Official | Entry names (60-65), the writer (223-282), the readers (340-396, 591-620), extras `objects/<key>` (826-840). | Apache-2.0. |
| Upstream `nd4j-api/.../linalg/factory/Nd4j.java` | Official | `Nd4j.write(INDArray, DataOutputStream)` (2764-2774) and `Nd4j.read(DataInputStream)` (2731-2754): shape-info buffer first, then data buffer. | Apache-2.0. |
| Upstream `nd4j-api/.../linalg/api/buffer/BaseDataBuffer.java` | Official | Buffer header: `readHeader` (1775-1791), `write` (1983-2029), `read`/`readContent` (1794-1975). | Apache-2.0. |
| Upstream `.../buffer/DataBuffer.java` (AllocationMode enum, 47-62), `.../buffer/DataType.java` (27-77, `fromInt` below), `.../shape/Shape.java` (`shapeInfoLength` 2725-2729), `.../shape/options/ArrayOptionsHelper.java` (dtype bit flags 49-64) | Official | Enum orders and shape-info layout. | Apache-2.0. |
| Upstream `nn/conf/MultiLayerConfiguration.java`, `nn/conf/ComputationGraphConfiguration.java` | Official | JSON-serialised fields (`confs`, `inputPreProcessors`, `backpropType`, `dataType`, ... at MLC.java:74-104; `vertices`, `vertexInputs`, `networkInputs`, `networkOutputs`, `epochCount` at CGC.java:74-117). | Apache-2.0. The JSON mapper config was not read. |
| Upstream `nn/params/DefaultParamInitializer.java`, `ConvolutionParamInitializer.java` | Official | How the flat params vector is sliced per layer (below). | Apache-2.0. Only these two initializers read. |
| Upstream `.../dataset/api/preprocessor/serializer/NormalizerSerializer.java` | Official | `normalizer.bin` header (34, 218-246, 255-270). | Apache-2.0. |
| Upstream `nd4j-api/.../autodiff/samediff/serde/SameDiffSerializer.java` | Official, for contrast only | SameDiff uses a different file (`.sdnb`, "SameDiff Native Blob", line 72), not this format. | Apache-2.0. Not studied. |

Not consulted: user guide pages on konduit.ai; no vendor-confidential material used.

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| No version field in the zip or JSON (none found in MLC/CGC field lists). Generation is visible from the ND4J header (below) | ND4J/DL4J releases, not mapped to numbers here | **Legacy header**: allocation mode `DIRECT`/`HEAP`/`JAVACPP`, int32 length, shape-info buffer of type `INT` (32-bit ints), data type FLOAT/DOUBLE/INT (Netron dl4j.js:340-352, 357, 370-374; BaseDataBuffer.java:1780-1784). **Current header**: allocation mode `LONG_SHAPE` or `MIXED_DATA_TYPES`, int64 length, element dtype recorded in the shape-info "extras" word (Nd4j.java:2743-2750; BaseDataBuffer.java:1775-1784, 1984-1986). Code comments tie the dtype-in-config change to "beta3 or earlier" (ModelSerializer.java:427; MLC.java:95 "Default to float for deserialization of beta3 and earlier nets"): unconfirmed which release started writing the new header. | all four local-fetch samples use the legacy `JAVACPP` header (fingerprint check) |

Also in sources: pre-`1.0.0-beta` JSON used a wrapper-object style (`{"dense": {...}}`) instead of `"@class"` (Netron dl4j.js:275-293 handles both; MLC.java:231-245 mentions pre-1.0.0-alpha/beta JSON formats).

## Samples
Public, tiny, downloaded to the scratchpad (`dl4j-samples/`), only first and last 4 KiB read. They are the Netron test models; the zoo weights were stripped (coefficients.bin holds only the headers, see Inferences) and the zips were re-packed by an Info-ZIP-style tool (entry order and Unix extra fields, see Inferences). License: unknown (posted in a Netron GitHub issue; treat as not redistributable; do not commit).

| File | sha256 | Size | Version | Source | License | Produced by |
| --- | --- | --- | --- | --- | --- | --- |
| nasnetmobile_dl4j_inference.v1.zip | 3e19a7f3ecf6782b8863b6c3dad59ab22fb700539f7e271f43e2aa0991270790 | 30245 | legacy header, DOUBLE data | https://github.com/lutzroeder/netron/files/11928662/nasnetmobile_dl4j_inference.v1.zip | unknown | DL4J zoo model (Keras import), re-zipped |
| tiny-yolo-voc_dl4j_inference.v2.zip | 64f7dd652632323cc46006bb390251a58f525d9b643ae587edcb42828ee08c7a | 126814 | legacy header, FLOAT | https://github.com/lutzroeder/netron/files/11928661/tiny-yolo-voc_dl4j_inference.v2.zip | unknown | as above; has `updaterState.bin` |
| unet_dl4j_segment_inference.v1.zip | 2d8787cb8573b14a8bd3a7b9eff9afd985a7c5ed7dce4119f728b57300cbd7c3 | 5224 | legacy header, FLOAT | https://github.com/lutzroeder/netron/files/11928659/unet_dl4j_segment_inference.v1.zip | unknown | as above |
| xception_dl4j_inference.v2.zip | f10400cf1223b8151287e0d9c7cc365590578d95b984c322404ec8aee090033c | 7531 | legacy header, FLOAT | https://github.com/lutzroeder/netron/files/11928660/xception_dl4j_inference.v2.zip | unknown | as above |

Local: none in `tests/data` / `tests/labs` (searched by name: `*dl4j*`, `*nd4j*`, `coefficients.bin`, `configuration.json`). To generate fresh samples with the current-generation header: a small Java program calling `ModelSerializer.writeModel(model, file, saveUpdater)` on a 2-layer MultiLayerNetwork (needs a JVM + Maven artifacts: toolchain, not a blocker; not tried).

## Schema and family
- Schema: none. No `.proto`/`.fbs`. JSON member is Jackson serialisation of Java config classes (no JSON Schema published; field names come from the Java classes listed in Sources). Binary members are a hand-written big-endian layout (below); the layout is simple enough to implement from the sources, nothing to ship.
- Netron reader: yes (`source/dl4j.js`, legacy header only, graph only).
- Family: closest catalog row is "Zip of pickles + `data/<n>` blobs" (zip container with named members); copy `lazy/zip` for the container and `lazy/json` for `configuration.json`. The ND4J array needs a new small big-endian state (closest template: the `lazy/safetensors` header-then-blob pattern, or `lazy/gguf` for typed headers). No protobuf/flatbuffers involved.

## Identification
- Container: zip (`PK\x03\x04`), pparse already parses it. Members to look for: `configuration.json` and `coefficients.bin` (ModelSerializer.java:62-63); optional `updaterState.bin`, `normalizer.bin`, `noParams.marker`, `preprocessor.bin` (60-65), `objects/<key>` (832).
- `coefficients.bin` magic, decompressed, at offset 0 (the first thing in the member): a Java `writeUTF` string (uint16 BE length + bytes: Netron reader `string()` at dl4j.js:417-422; Java side BaseDataBuffer.java:1778, 1984) holding the allocation mode: legacy `00 07 "JAVACPP"` (also the Netron signature, dl4j.js:16), expected for the other modes by construction: `00 06 "DIRECT"`, `00 04 "HEAP"`, `00 0A "LONG_SHAPE"`, `00 10 "MIXED_DATA_TYPES"` (unconfirmed on samples; derived from AllocationMode names, DataBuffer.java:47-62). E4 for JAVACPP (fingerprint check, 4 files), E1 for the others.
- Cheap structural checks (first 4 KiB of the zip is enough for zip metadata and, for small `coefficients.bin`, its content; for large deflated members only the first few KiB after decompression are needed):
  1. alloc string in the set above;
  2. length: int32 if alloc is DIRECT/HEAP/JAVACPP else int64 (BaseDataBuffer.java:1780-1784);
  3. type string (`INT` for the legacy shape buffer, `LONG` expected in current files, unconfirmed);
  4. shape-info element count must equal `2*rank+4` where rank is the first element (Shape.java:2725-2729; Netron dl4j.js:364-365; rank 0 special-cased to length 6 in Shape.java:2726-2727);
  5. last shape-info element is the order char (`0x63` = 'c' seen in all four samples; Netron dl4j.js:368);
  6. second header (alloc, length N, element type); then `N * elemsize` bytes. In the samples the data is missing; for `updaterState.bin` of tiny-yolo, uncompressed size 126894254 = 70 header bytes + 4 * 31723546, exactly (E3).
- JSON member: first byte `{`; Netron match needs top-level `confs` (MultiLayerNetwork) or `vertices` (ComputationGraph) (dl4j.js:12). Samples start `{\r\n  "backprop" : true,` (Jackson pretty-printer with CRLF, produced on Windows).
- Distinguish from: other zips (PyTorch has `data.pkl`, Keras/TF SavedModel different names; the DL4J signature is the pair of member names plus the header); OpenVINO `.bin` (Netron filter, dl4j.js:25-27, drops a configuration/openvino pairing); bare ND4J arrays saved with `Nd4j.saveBinary` (same header, no zip, `.bin`); SameDiff `.sdnb` / FlatBuffers files (different format, SameDiffSerializer.java:72); Keras HDF5 (not DL4J's native form).
- Probe design: Rank.STRUCTURE on zip with both member names (STRONG: member names + JAVACPP/other alloc header check); Rank.EXTENSION is useless (`.json`/`.bin`/`.zip`). Weak signals: `configuration.json` begins with `{` and contains `"confs"` or `"vertices"`, member order, `updaterState.bin` present.

## File map
Not covered in breadth pass, except what a source states (all unconfirmed unless marked).

Outer: zip; per ModelSerializer.writeModel entry order (ModelSerializer.java:236-280): `configuration.json`, `coefficients.bin`, then either nothing or `noParams.marker` (when params are null, 251-252), `updaterState.bin` (only if `saveUpdater` and updater state non-empty, 262-270), `normalizer.bin` (if a normalizer is given, 278-280). Observed samples were re-packed and list `coefficients.bin` first (see Inferences); readers look entries up by name (ModelSerializer.java:367, 379, 390 via map), so order is not significant.

`coefficients.bin` / `updaterState.bin` (decompressed), per Nd4j.write (Nd4j.java:2764-2774) and BaseDataBuffer.write (1983-1986), reader side 2731-2754:

| Offset | Length | Name | Type/Encoding | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| 0 | 2+len | shape buffer: alloc mode | `writeUTF` (u16 BE length + chars) | E4 (samples) | no |
| next | 4 or 8 | shape buffer: element count `S` | int32 for DIRECT/HEAP/JAVACPP, int64 otherwise (BaseDataBuffer.java:1780-1784) | E4 | no |
| next | 2+len | shape buffer: element type | `writeUTF`, `INT` in samples | E4 | no |
| next | `S` * (4 or 8) | shape info | `[rank, shape[rank], stride[rank], extras, ews, order]`, S = 2*rank+4 | E3 (S=8, rank=2 in samples: 2,1,N,1,1,0,1,0x63) | no |
| next | 2+len, 4 or 8, 2+len | data buffer header: alloc, element count `N`, element type | as above | E4 | no |
| next | `N` * elemsize | data (big-endian) | element type from header | E3 (updater arithmetic) | no |

For `updaterState.bin` the same structure. `normalizer.bin`: `writeUTF("NORMALIZER")`, int32 version (1), `writeUTF(type)`, optional `writeUTF(custom class)`, then a strategy-specific body (NormalizerSerializer.java:218-246, 255-270).

## Structures
Layouts above are from sources (marked unconfirmed except where the file map says E3/E4). Field details:
- Shape-info (current generation, from sources, unconfirmed on a sample): dtype is carried in the `extras` word at `S - 3` (Nd4j.java:2750), bit flags in ArrayOptionsHelper.java:49-64 (e.g. BFLOAT16 2048, HALF 4096, FLOAT 8192, DOUBLE 16384, INT 131072, LONG 262144, BOOL 524288, BYTE 32768, SHORT 65536, UTF8 1048576, unsigned 8388608; sparse/compressed/empty bits 2/4/8). In legacy samples the `extras` word is 0 and the dtype comes from the data header (Nd4j.java:2746-2750).
- ND4J element types written by `BaseDataBuffer.write`: DOUBLE, FLOAT, HALF, BFLOAT16, LONG, UINT64, INT, UINT32, SHORT, UINT16, BYTE, UBYTE, BOOL (BaseDataBuffer.java:1987-2027). `COMPRESSED` carries a compression-algorithm string and three int64 (compressed length, original length, element count) then raw bytes (BaseDataBuffer.java:1887-1900; unconfirmed that writers produce it). `UTF8`/`UTF16`/`UTF32`/`UNKNOWN` exist in the enum (DataType.java:27-77) but are not written by `write` (no case, 1987-2028).
- `configuration.json` top level (read from tiny-yolo, ComputationGraph): `backprop, backpropType, cacheMode, defaultConfiguration, epochCount, inferenceWorkspaceMode, iterationCount, networkInputs, networkOutputs, pretrain, tbpttBackLength, tbpttFwdLength, topologicalOrder, topologicalOrderStr, trainingWorkspaceMode, vertexInputs, vertices` (observed in a sample, E1; most match the CGC.java:74-117 field list). MultiLayerConfiguration fields: `confs, inputPreProcessors, backpropType, tbpttFwdLength, tbpttBackLength, validateOutputLayerConfig, trainingWorkspaceMode, inferenceWorkspaceMode, cacheMode, dataType, iterationCount, epochCount` (MLC.java:74-104).

## Tensors
- Metadata: `coefficients.bin` holds ONE flat parameter vector (row vector, shape `[1, N]` in samples: shape-info 2,1,N,...), not named tensors. Per-layer names, shapes and offsets must be derived from `configuration.json` (layer type, `nIn`, `nOut`, `kernelSize`, ...) by replaying the ParamInitializers, in layer order (MultiLayerNetwork `confs` order; ComputationGraph topological order: unconfirmed). Netron's reader cannot place tensors in the vector; it only creates shape-only tensors (dl4j.js:182-224).
- Per-layer slicing, from the two initializers read: Dense/feed-forward: `W` = first `nIn*nOut` values, then `b` (`nOut`), then optional layer-norm gain (`nOut`) (DefaultParamInitializer.java:113-132); `W` shape `{nIn, nOut}` (213), storage order unconfirmed (an `'f'` reshape appears at line 148 for gradients). Convolution: **bias first** (`nOut` values), then `W` of shape `[nOut, nIn, kH, kW]` in `'c'` order (ConvolutionParamInitializer.java:123-126, 157-164, 217). Netron's guesses differ (Dense W as `[nout, nin]` dl4j.js:210; Conv W as `kernel+[nin,nout]` dl4j.js:185), so Netron's tensor shapes should not be copied. Other layer types (LSTM, BatchNorm, separable conv, ...) not read.
- Data: inside `coefficients.bin` after the second header; offset base = start of the decompressed member (so tensor data offsets need a zip-member-relative window, and the member is deflated: random access needs the codec layer or a stored member). Alignment: none (stream format).
- Endianness: big-endian everywhere (Java `DataOutputStream`; Netron `binary.big-endian`, dl4j.js:37, 45).
- dtype mapping to registry (decision-2): FLOAT->F32, DOUBLE->F64, HALF->F16, BFLOAT16->BF16, INT->I32, LONG->I64, SHORT->I16, BYTE->I8, UBYTE->U8, UINT16->U16, UINT32->U32, UINT64->U64, BOOL->BOOL (names from BaseDataBuffer.java:1987-2027; registry names are the project's, not checked here).
- Lengths: element count `N` in header x element size (4/8/2/1: BaseDataBuffer.java:1836-1861 for MIXED_DATA_TYPES; legacy int/float 4, double 8).

## Graph
- Two shapes of graph in `configuration.json`: (1) MultiLayerNetwork: ordered list `confs`, each with a `layer` object (Netron treats it as a linear chain, input named `input`, dl4j.js:127-140); (2) ComputationGraph: `vertices` map name -> vertex, `vertexInputs` map name -> ordered input names, `networkInputs`, `networkOutputs` (CGC.java:74-104; Netron dl4j.js:83-125). Edges are by name; no indices.
- Node record: Jackson polymorphic with `"@class"` (e.g. `org.deeplearning4j.nn.conf.graph.LayerVertex`, `org.deeplearning4j.nn.conf.layers.ConvolutionLayer`, `org.nd4j.linalg.activations.impl.ActivationIdentity`; observed in tiny-yolo), or the legacy wrapper-object style (Netron dl4j.js:275-293). `LayerVertex.layerConf.layer` holds the layer; `layerConf.variables` lists parameter names (dl4j.js:108-109; the observed vertex also has `l1ByParam`/`l2ByParam` maps keyed by `W`, `mean`, `var`, `gamma`, `beta`). Netron handles only `LayerVertex`, `MergeVertex`, `ElementWiseVertex`, `PreprocessorVertex` (105-121); other vertex classes exist upstream (not enumerated here).
- Constants/initializers: no separate constants; all parameters live in the flat vector. No subgraphs or control flow (RNN handling is config only: `backpropType`, `tbptt*`).
- Preprocessors between layers: `inputPreProcessors` map (MLC.java:75), `PreprocessorVertex` in graphs.

## Provenance metadata
Not covered in breadth pass. Sources only show: `epochCount`, `iterationCount` and `dataType` (MultiLayerConfiguration) in the config JSON; no producer/version string found in the config field lists. Zip entry timestamps/extra fields belong to whoever wrote the zip. Observed (tiny-yolo): `trainingWorkspaceMode`, `inferenceWorkspaceMode`, `cacheMode` settings.

## Companion files and dependencies
- No companion files: everything is inside the zip.
- Container dependency: zip (done in pparse, `lazy/zip`, incl. zip64); JSON parser exists (`lazy/json`). Deflate decoding needed for members (zlib via the codec layer).
- Java object serialization streams (`ObjectOutputStream`) appear in `preprocessor.bin` (ModelSerializer.java:390-396) and `objects/<key>` extras (826-836). pparse has no parser for these; they should be kept as opaque `embedded` regions, never deserialised (deserialising can execute code). No `pparse-cont:` task created: rare entries, opaque is acceptable for now.
- No encryption.

## Schemas
None shipped (no schema exists).

## Inferences
Fingerprint check, 2026-12-04, four public tiny samples, first/last 4 KiB only (nothing else read):
- I1 (E4): all four are zips (`PK\x03\x04` at 0, EOCD in the last 4 KiB, central directory wholly inside the last 4 KiB with 2-3 entries and the entry names `coefficients.bin`, `configuration.json`, `updaterState.bin` (tiny-yolo only)). Entry order is `coefficients.bin` (local header offset 0), `configuration.json`, `updaterState.bin`, which is NOT ModelSerializer's write order (config first, ModelSerializer.java:236-242); so these zips were re-packed. Version made by `0x031E` (Unix), UT/ux Unix extra fields in local headers, deflate (method 8), no data descriptors (flags 0), no zip comment. Counter-evidence checked: the Java `ZipOutputStream` normally sets bit 3 (data descriptor; from general Java knowledge, unconfirmed); zero here is consistent with re-packing. Original writer behaviour (data descriptor flag) therefore unverified.
- I2 (E4): `coefficients.bin` decompresses (members fit in the head 4 KiB) to exactly 70 bytes (nasnet: 71): `00 07 "JAVACPP"`, int32 8, `00 03 "INT"`, eight int32 `[2, 1, N, 1, 1, 0, 1, 0x63]`, `00 07 "JAVACPP"`, int32 `N`, `00 05 "FLOAT"` (nasnet: `00 06 "DOUBLE"`), then EOF. N = 5326716 (nasnet), 15867885 (tiny-yolo), 22910480 (xception), 31466753 (unet). Header matches Netron's reader (dl4j.js:338-378) field for field, and rank 2, 2*2+4 = 8 elements as per Shape.java:2725-2729. The array data is absent in all four (stripped); Netron's `position + size <= length` guard (dl4j.js:381) is for exactly this.
- I3 (E3): tiny-yolo `updaterState.bin` header says N_u = 31723546 float elements; central-directory uncompressed size 126894254 = 70 + 4 * N_u exactly. Its first decompressed bytes are the same header layout followed by zeros (compressed 123215 bytes -> 126.9 MB: updater state is all zeros, as for an untrained optimizer). N_u ~ 1.9992 x N_params (consistent with two-moment updaters such as Adam; not all params carry state; unconfirmed reason).
- I4 (E1/E2 vs CGC.java): tiny-yolo `configuration.json` (3046 bytes deflated, entirely inside the first 4 KiB) decodes as JSON, 17 top-level keys as listed under Structures, 32 vertices all `LayerVertex`, `networkInputs ["input_1"]`, `networkOutputs ["outputs"]`; keys match the `ComputationGraphConfiguration` fields (CGC.java:74-117) plus `defaultConfiguration`, `pretrain`, `topologicalOrder`, `topologicalOrderStr`, `backprop` that were not in the field list I read (older-era fields; unconfirmed). No `dataType` key at top level (old generation).
- Negative finding: Netron's `INT`-only shape header support (dl4j.js:357) cannot open current-generation files; nothing in the four samples exercises the `LONG_SHAPE` / `MIXED_DATA_TYPES` header.

## Open questions / next session
1. (Answered 2026-12-23, I6.) Current-generation header: confirm bytes of a file written by a recent ND4J (alloc `MIXED_DATA_TYPES`, shape buffer type `LONG`, int64 lengths, dtype in `extras`). Needs a small Java-produced sample (JVM + `ModelSerializer`), or a public one from a recent DL4J example/zoo repo; not found yet. Also whether `HALF`/`BFLOAT16`/`COMPRESSED` ever occur in `coefficients.bin`.
2. (Answered 2026-12-23, I8; component order E1.) Layout of `updaterState.bin` beyond the ND4J header: per-updater blocks (`UpdaterBlock`) and ordering vs params were not read; check Adam/Nesterov/RMSProp state sizes against layer param counts.
3. (Answered 2026-12-23 for LSTM, SimpleRnn, Bidirectional, conv, separable, depthwise and graphs, I7.) Parameter ordering across layers for ComputationGraph (topological order list `topologicalOrder`?) and the remaining initializers (LSTM, BatchNorm param keys `gamma, beta, mean, var`, separable conv, embedding, ...). Verify against a sample with real weights (all four local-fetch samples have weights stripped).
4. (Answered, I6: yes.) Whether real `ModelSerializer` zips carry zip data descriptors (flags bit 3), which matters for the lazy zip parser reading local headers sequentially (samples were re-packed, I1).
5. `normalizer.bin` bodies per strategy, `preprocessor.bin` / `objects/*` (Java serialization), `noParams.marker` (zero-length member, ModelSerializer.java:251-252).
6. JSON: full set of vertex/layer `@class` names, legacy wrapper-object style, `topologicalOrder*` fields; character set of the JSON (writer uses `json.getBytes()` with the platform default charset, ModelSerializer.java:238; ASCII in samples).
7. Conflict with `ident/extensions.py`: replace the "Protobuf based" note, add `.zip` (with member names) to the identification entry.
8. Release mapping: which DL4J release introduced the `LONG_SHAPE` and `MIXED_DATA_TYPES` headers (version table above has none).

## Test vectors
Per sample (all local-fetch, 4 KiB head/tail only):
- tiny-yolo-voc_dl4j_inference.v2.zip: 3 entries; `coefficients.bin` usize 70, N=15867885 FLOAT; `configuration.json` usize 58545, 32 LayerVertex; `updaterState.bin` usize 126894254 = 70 + 4*31723546. Expected tensor count: n/a without weights (params flat vector 1 x 15867885).
- nasnetmobile_dl4j_inference.v1.zip: 2 entries; `coefficients.bin` usize 71, N=5326716 DOUBLE; `configuration.json` usize 1183699.
- unet_dl4j_segment_inference.v1.zip: 2 entries; usize 70, N=31466753 FLOAT; config usize 136251.
- xception_dl4j_inference.v2.zip: 2 entries; usize 70, N=22910480 FLOAT; config usize 230517.
Coverage: only zip structure and the ND4J headers are accounted for; JSON content and array data not mapped (breadth pass).

## Phase B-E results (2026-12-14)
Implemented: `lazy/dl4j` (probe on zip member names, STRUCTURE; zip -> config summary -> ND4J headers -> per-layer parameter slices), `view/dl4j.py`, CLI `pparse dl4j view`, tests `tests/unit/test_dl4j_parser.py` + generator `fixtures_dl4j.py`. Samples: the four public zips (sha256 above) re-fetched to the scratchpad; set `PPARSE_DL4J_SAMPLES` to run `test_real_samples`.
- I5 (E3): sum of per-layer parameter counts equals the `coefficients.bin` element count N on all four samples (nasnet 5326716, tiny-yolo 15867885, unet 31466753, xception 22910480), using: Convolution = `hasBias? nOut : 0` + `nOut*nIn*kH*kW`; BatchNormalization = `4*nOut` (`2*nOut` when `lockGammaBeta`); Dense = `nIn*nOut + (hasBias? nOut)`; SeparableConvolution2D = `nIn*mult*kH*kW + nIn*mult*nOut + bias`; Activation/Subsampling/ZeroPadding/Cropping2D/GlobalPooling/Upsampling2D/Dropout/Yolo2Output = 0. Sizes are E3; the order of the slices *within* a layer (BN gamma,beta,mean,var; Conv bias before W) and the **layer order** for graphs (`topologicalOrderStr`, else `vertices` key order; nasnet has no `topologicalOrderStr`) is E1 (sources + plausibility): the samples have no weights, so order cannot be checked. Separable conv is emitted as one `params` slice. (Superseded 2026-12-23: split into `b`, `W`, `pW` per SeparableConvolutionParamInitializer and confirmed by forward pass, I7. Tensor counts are now nasnet 1126 and xception 236.)
- Parser behaviour: slices are produced only when every layer has a rule and the sum equals N, otherwise a diagnostic and no tensors. Tensor `data` nodes exist only when the member holds the bytes (all four public samples are stripped: tensor metadata only, regions list `missing`).
- Dense `W` is viewed Fortran-order (`order f`, E1, from DefaultParamInitializer reshape 'f').
- Negative: no sample exercises `LONG_SHAPE`/`MIXED_DATA_TYPES`; those headers are covered only by generated fixtures (E1).
- Not done: `updaterState.bin` content layout, `normalizer.bin`, `preprocessor.bin`/`objects/*` (Java serialization, left unparsed), LSTM/embedding/other initializers, provenance beyond `metadata` (kind, alloc, dtype, parameter count). Coverage: zip structure, config summary and ND4J headers known; array data unverifiable on the samples.

## Current-generation samples and verification (2026-12-23, yannt-96s)

Samples: DL4J's own regression-test models in
[KonduitAI/dl4j-test-resources](https://github.com/KonduitAI/dl4j-test-resources) (Apache-2.0), under
`src/main/resources/regression_testing/`. They carry real weights and a saved input and output per model. Hashes
are in [tests/labs/dl4j/README.md](../../tests/labs/dl4j/README.md). The 100b6 models with their inputs and outputs,
and the three 0.8.0 zips, are committed in `tests/data/dl4j` (Apache-2.0, SOURCE.txt). The 1.0.0-beta4 and beta6 files are
ModelSerializer zips named `.bin`. The 0.8.0 files (`080_ModelSerializer_Regression_{MLP,LSTM,CG_LSTM}_1.zip`) were
saved with `params = linspace(1..N)`.

Sources added (deeplearning4j tag `deeplearning4j-1.0.0-beta6`, Apache-2.0; `master` where noted):
`GravesLSTMParamInitializer`, `GravesBidirectionalLSTMParamInitializer`, `LSTMParamInitializer` (master),
`SimpleRnnParamInitializer` (master), `BidirectionalParamInitializer` (master),
`DepthwiseConvolutionParamInitializer` / `SeparableConvolutionParamInitializer` (master), `LSTMHelpers`,
`SimpleRnn`, `BidirectionalLayer`, `BatchNormalization` (`getUpdaterByParam` 175-187), `LegacyJsonFormat`
(@JsonSubTypes 86-125), `BaseMultiLayerUpdater` (77-144), `UpdaterUtils`, nd4j `AdamUpdater` (75-77),
`RmsPropUpdater` (64-76), `NesterovsUpdater` (64-70), and the regression-test `customlayer100a/CustomLayer.java`
(96-103: DefaultParamInitializer).

Findings:
- I6 (E4): current-generation header confirmed. 1.0.0-beta4/beta6 `coefficients.bin` and `updaterState.bin` start
  with `MIXED_DATA_TYPES`, a `LONG` shape buffer and int64 counts, with HALF, FLOAT and DOUBLE data (CustomLayerExample
  half/float/double). Unrepacked ModelSerializer zips do use data descriptors (bit 3), which answers open
  question 4: Synthetic* (beta4/beta6) on every member, 0.8.0 (`JAVACPP`) on every member, and CustomLayer beta4
  on the arrays. The beta6 CustomLayer zips have none, so the lazy zip reader must handle both.
- I7 (E3): slice layouts are confirmed by forward passes. pparse's slices, run through numpy versions of the
  beta6 layer code, reproduce the saved outputs:
  - CustomLayerExample (Dense, custom layer, Output): double 5.6e-17, float 1.3e-8, half 1.1e-4. Dense/Output
    `W [nIn,nOut]` is 'f' order followed by `b`. A C-order reading misses by 0.10.
  - SyntheticBidirectionalRNNGraph: 7.8e-8. This confirms LSTM `W [nIn,4n]`, `RW [n,4n]`, `b [4n]` with gate
    columns block input | forget | output | input modulation (i,f,g,o misses by 1.2e-2), SimpleRnn `W, RW, b`,
    Bidirectional forward slices (prefix `f`) before backward (prefix `b`) (swapped misses by 0.10), MergeVertex
    order, and graph layer order from `topologicalOrderStr`.
  - SyntheticCNN: 5.6e-8. This confirms convolution bias first, then `W [out,in,kH,kW]` 'c' (W first misses by
    0.042); separable `b, W [mult,nIn,kH,kW], pW [nOut,nIn*mult,1,1]`; and depthwise `b, W [kH,kW,nIn,mult]`
    (another reshape misses by 0.076).
- I8 (E3 sizes, E1 component order): the updater state is sliced per parameter and component
  (`<param>/<component>`). BaseMultiLayerUpdater walks parameters in vector order and starts a new block whenever
  the per-parameter `IUpdater` differs. Bias parameters use `biasUpdater` when one is set. BatchNormalization `mean`/`var`/`log10stdev`
  always use NoOp. Each block's view holds its components one after another (Adam M then V; RmsProp G; Nesterovs V).
  All modern samples tile exactly: Adam 2N without BatchNormalization; RmsProp N, initialised to epsilon
  (`RmsPropUpdater.java:68`, seen as 1e-8). The tiny-yolo Netron sample (Adam, weights stripped) confirms the BatchNormalization rule: its
  `updaterState.bin` header (N_u = 31,723,546) is tiled exactly by 52 slices, since
  N_u = 2 x (15,867,885 - 2 x 3,056), where 3,056 is the BN channel total 16+32+...+1024+1024. The models were saved untrained (Adam state is all zero), so M/V order is from source.
  0.8.0 `updater` enum strings (`RMSPROP`, `NESTEROVS`) predate UpdaterBlock and get a diagnostic, not slices.
- New layout rules: LSTM, GravesLSTM (`RW [n,4n+3]` peepholes), GravesBidirectionalLSTM (`WF,RWF,bF,WB,RWB,bB`),
  SimpleRnn (+`g [2n]` with layer norm), Bidirectional (wrapped rules twice), DepthwiseConvolution2D, separable
  split into `b/W/pW` (replacing the single `params` slice), DenseLayer layer-norm `g`, RnnOutputLayer,
  EmbeddingLayer (DefaultParamInitializer), CnnLossLayer/RnnLossLayer (no params), BatchNormalization `log10stdev`
  with `useLogStd`, the regression `customlayer100a.CustomLayer` by full class name, and pre-1.0 wrapper names
  mapped through LegacyJsonFormat (`dense`, `output`, `rnnoutput`, `gravesLSTM`, ...).
- Graph view: `Dl4j.graph()` returns the `pparse-graph` shape (inputs, nodes with op, vertex, inputs,
  attributes and tensors, name-keyed edges, outputs, errors). It is built from `vertexInputs`, `networkInputs`
  and `networkOutputs`, or as a chain over `confs`. Unknown input vertices and outputs are reported as errors.

Still open: the per-updater layout for AdaGrad, AdaDelta, AdaMax, Nadam and AMSGrad (sources not read; diagnosed);
pretrain layers (VAE, AutoEncoder) with their own updater blocks; a trained sample with non-zero updater state; the
`normalizer.bin`, `preprocessor.bin` and `objects/*` bodies; and release mapping of the header change (the beta4
files already use MIXED_DATA_TYPES).
