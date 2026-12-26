# Ten-day pparse format schedule

**Planning snapshot · 2026-12-14 · Beads `yannt-ayu`**

The schedule assigns **70 regular format tickets over ten workdays**. Each day carries seven tickets and **568–571k estimated tokens**, within 0.3% of the 569.6k daily mean. The ten days book **5.696M tokens**. Allow **90k additional tokens per day** for revised estimates, shared regressions and the Day 1 readiness checks. Peak planned capacity with reserve is **661k tokens per day**, or **6.596M across ten days** if the entire reserve is used.

## Scope and estimating method

The inventory comes from the live Beads snapshot, using non-closed `pparse <format>` issues with a matching `FORMAT-<format>.md`. It covers the original 61-format breadth pass and nine additions. Container, codec, scanner, shared-infrastructure and umbrella tickets sit outside the 70 format estimates. Seven tickets start with a dedicated parser or format-specific view. The other 63 rows identify the shared reader, schema or new parser route. Generic readers and shipped schemas reduce the adapter work. [Phase A inventory](REPORT.md) · [Identification and difficulty reference](FORMAT-OVERVIEW-IDENT.md) · [Later format inventory](FORMAT-MISSING.md)

| Estimate column | Work included |
| --- | --- |
| Evidence | Read the issue and current code, obtain or generate representative samples, verify byte ranges against an independent oracle, and settle the remaining design. Existing lab results reduce this allowance. |
| Build | Implement the supported format path, including schema or state changes, format registration, applicable tensor and graph views, fixtures and format documentation. Multiple encodings, companion joins and new binary states increase this allowance. |
| Verify | Review the implementation and run applicable probe, truncation/resume, load-order, resource-limit, audit, XML, CLI and regression checks. Record acceptance evidence in Beads. |

Each estimate counts cumulative model input, including source excerpts and tool output, plus visible output and reasoning. Numbers are in thousands of tokens across all passes on a ticket. Base estimates reflect the current parser, available evidence and remaining acceptance work. The calculation applies planning factors of **1.0× for medium**, **1.2× for high** and **1.4× for xhigh**, rounded per stage to the nearest 1k. These are scheduling assumptions. Ticket totals use the same planning scale for both vendors, with one vendor choice per pass. The 3k daily spread describes the arithmetic balance. Actual usage can vary substantially with cache behavior, fixture availability and the number of review passes.

For calibration, GGUF starts from 6k evidence, 13k build and 16k review because the rewrite and oracle work are present. SentencePiece starts from 13k, 19k and 11k for a new adapter over the protobuf reader. Paddle starts from 32k, 69k and 24k for several new data paths and a draft design. Applying the effort factors gives 38k, 43k and 157k respectively.

Use the first day's observed token usage to recalibrate evidence, build and verification separately. Compare the GGUF closeout, a schema adapter and a multi-artifact parser before moving tickets. If a gate stalls, pull forward ready work with a similar token estimate, keep the dependency order and leave the blocked acceptance items visible in Beads. The 90k reserve is capacity for ordinary revisions and regressions. Vendor access and maintainer decisions also take elapsed time, which the token totals do not model.

## Model and effort recommendations

Use **Evidence → Build → Verify** for each row below. The build setting favors efficient implementation after a verified design. The review setting increases on work involving offsets, cross-file ownership, unsafe length handling or subtle format variants.

| Profile | Typical remaining work | Anthropic, in phase order | ChatGPT Work / Codex, in phase order |
| --- | --- | --- | --- |
| Finish | Ready backend or rewrite, with focused fixes and acceptance review | Opus 5.5 medium → Sonnet 5.5 medium → Opus 5.5 high | GPT-6.2 Sol medium → GPT-6.2 Sol medium → GPT-6.2 Astra high |
| Schema | Published schema or small grammar with a clear adapter path | Opus 5.5 medium → Sonnet 5.5 medium → Opus 5.5 medium | GPT-6.2 Sol medium → GPT-6.2 Sol medium → GPT-6.2 Sol medium |
| Adapter | An existing reader with format-specific metadata, variants or claims to validate | Opus 5.5 high → Sonnet 5.5 medium → Opus 5.5 high | GPT-6.2 Astra high → GPT-6.2 Sol medium → GPT-6.2 Astra high |
| Layout | New state machine, multiple streams or substantial tensor and graph work | Opus 5.5 high → Sonnet 5.5 high → Opus 5.5 high | GPT-6.2 Astra high → GPT-6.2 Sol high → GPT-6.2 Astra high |
| Complex | Difficult reverse-engineering, shared parser changes or several large variants | Opus 5.5 xhigh → Opus 5.5 high → Opus 5.5 high | GPT-6.3 Astra xhigh → GPT-6.2 Astra high → GPT-6.2 Astra high |
| Evidence-limited | Costly investigation followed by a bounded parser where the evidence supports it | Opus 5.5 xhigh → Sonnet 5.5 medium → Opus 5.5 high | GPT-6.3 Astra xhigh → GPT-6.2 Sol medium → GPT-6.2 Astra high |

Use GPT-6.2 Astra high for the xhigh evidence pass if GPT-6.3 Astra or its reasoning level is unavailable in the workspace. For a format with settled evidence, reassess the xhigh pass after the first saved byte map. The model and reasoning names follow the vendor documentation checked on the planning date and can appear differently in the Work or Codex selector. [Anthropic models](https://platform.claude.com/docs/en/models/overview) · [Anthropic effort](https://platform.claude.com/docs/en/build-with-claude/effort) · [OpenAI Work and Codex models](https://help.openai.com/en/articles/20001275-chatgpt-work-and-codex) · [OpenAI reasoning effort](https://developers.openai.com/api/docs/guides/reasoning#reasoning-effort)

## Prerequisites and completion gates

| When | Gate or handoff |
| --- | --- |
| Start of Day 1 | Check `bd ready` and the scheduled Beads designs. Use the reserve to surface Paddle design choices, Darknet D1–D3/D5, the Lasagne scope decision, the IMGDNN identification-only decision and requests for producer samples or toolchains. Seek licensed SDK access early where the format reference calls for it. |
| Days 1–3 | TFLite and SentencePiece precede LiteRT-LM. MLIR precedes JAX Export. TFLite precedes Circle. NumPy precedes the Hailo archive path. These are technical handoffs inferred from the format references. |
| Days 6–10 | Safetensors, SentencePiece and PyTorch precede Transformers. Espresso precedes Core ML’s compiled-companion path. Close or resolve the formal joblib dependency `yannt-cvh` before closing Lasagne or scikit-learn. Its implementation and fixtures are already present, with review decisions still listed in Beads. |
| Container reuse | The estimates reuse the landed protobuf text, HDF5, BSON, MessagePack, UBJSON, Java serialization, ELF, TF table, TFRecord, OCDBT and Zarr paths. Treat older Phase A container blockers as historical. If a consumer exercises the open HDF5 hard-link ordering case `yannt-5bv.1.4`, record that specific dependency. |
| Evidence and vendor access | Evidence-limited budgets cover investigation and the measured envelope or records. Full closure for Cambricon, IMGDNN, SnapML, TensorRT and VNNModel remains conditional on available evidence and accepted scope. Acuity weights, Hailo HAR, Espresso pbze, NNC compressed tensors and QNN context bodies have separate gaps called out in their rows. No credible full-decode estimate is available for an undocumented body before evidence arrives. |
| End of each ticket | Close the Beads issue when the accepted release scope and its verification pass. Preserve opaque ranges and record any unsupported branch, missing evidence or pending decision against the existing issue. The schedule books work for all 70 issues. Closure of a gated issue is conditional. |

## Daily load

All values are estimated thousands of tokens. The reserved capacity is additional to the format work.

| Day | Tickets | Evidence | Build | Verify | Booked | With 90k reserve |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 7 | 158 | 269 | 143 | **570** | 660 |
| 2 | 7 | 161 | 277 | 130 | **568** | 658 |
| 3 | 7 | 182 | 256 | 132 | **570** | 660 |
| 4 | 7 | 208 | 234 | 127 | **569** | 659 |
| 5 | 7 | 171 | 275 | 125 | **571** | 661 |
| 6 | 7 | 194 | 246 | 130 | **570** | 660 |
| 7 | 7 | 168 | 274 | 129 | **571** | 661 |
| 8 | 7 | 190 | 254 | 124 | **568** | 658 |
| 9 | 7 | 197 | 246 | 126 | **569** | 659 |
| 10 | 7 | 203 | 238 | 129 | **570** | 660 |
| **Total** | **70** | 1,832 | 2,569 | 1,295 | **5,696** | **6,596** |

## Work by day

Estimates within each row run in evidence, build and verification order. The profile names refer to the Anthropic and ChatGPT/Codex settings above.

### Day 1 · 570k tokens

| Format | Beads | Starting point | Model profile | Evidence / build / verify · total k | Remaining work and exit evidence |
| --- | --- | --- | --- | ---: | --- |
| [gguf](FORMAT-gguf.md) | `yannt-ygr` | Dedicated rewrite present | Finish | 6 / 13 / 19 · **38** | Audit the new code against open acceptance criteria and lab oracles. The focused suite passed 53 tests with 3 skips. Review split shards, resume, XML and CLI, and fix remaining gaps. |
| [safetensors](FORMAT-safetensors.md) | `yannt-nln` | Dedicated parser + shard claims | Adapter | 14 / 25 / 19 · **58** | Verify dtype/byte coverage and malformed headers, then fix shard/index discrimination and lazy companion validation. |
| [tflite](FORMAT-tflite.md) | `yannt-43z` | Dedicated FlatBuffers view | Layout | 25 / 47 / 22 · **94** | Refresh schemas and dtype IDs, verify appended/external buffers, and cover nested subgraphs and custom-options handoffs. |
| [paddle](FORMAT-paddle.md) | `yannt-l10` | New tensor reader + multi-format adapter | Complex | 45 / 83 / 29 · **157** | Follow the draft scope for ProgramDesc, DenseTensor ordering, pickle and PIR companions. Resolve open design choices before dependent work. Paddle Lite `.nb` is a later plan. |
| [bigdl](FORMAT-bigdl.md) | `yannt-2pl` | Protobuf adapter | Adapter | 20 / 26 / 17 · **63** | Walk BigDLModule and global storage, map tensor references, and validate a separate big-endian weight file. |
| [weka](FORMAT-weka.md) | `yannt-h9z` | Java serialization adapter | Adapter | 18 / 28 / 17 · **63** | Use the J48 and BSI oracles, project Weka class layouts with the static collection profile, and keep unknown class bodies bounded. |
| [dl4j](FORMAT-dl4j.md) | `yannt-8te` | ZIP/JSON adapter + tensor stream | Layout | 30 / 47 / 20 · **97** | Verify Java-produced coefficients, map big-endian tensor ordering and config joins, then handle the verified updater metadata. |

### Day 2 · 568k tokens

| Format | Beads | Starting point | Model profile | Evidence / build / verify · total k | Remaining work and exit evidence |
| --- | --- | --- | --- | ---: | --- |
| [numpy](FORMAT-numpy.md) | `yannt-x0n` | New NPY reader + ZIP adapter | Schema | 13 / 23 / 13 · **49** | Validate versioned headers, byte order and Fortran layout, expose NPZ members, and map object data through the static pickle reader when supported. |
| [sentencepiece](FORMAT-sentencepiece.md) | `yannt-wzq` | Protobuf adapter | Schema | 13 / 19 / 11 · **43** | Pin the official proto, distinguish .model collisions, expose tokenizer pieces and verify a complete real fixture. |
| [mlir](FORMAT-mlir.md) | `yannt-6vq` | New bytecode reader | Complex | 43 / 62 / 24 · **129** | Walk MLIR bytecode sections and varint references, check dialect/version boundaries, and expose the verified IR needed for JAX handoff. |
| [darknet](FORMAT-darknet.md) | `yannt-lij` | New cfg/weights reader, lab + plan | Adapter | 11 / 38 / 20 · **69** | Implement the verified seen-width and cfg-derived tensor layout, group cfg/weights, and run the stored oracles. D1–D3 and D5 require confirmation before phase 3. |
| [keras](FORMAT-keras.md) | `yannt-nzi` | HDF5/ZIP adapter | Adapter | 23 / 36 / 20 · **79** | Generate .keras and legacy HDF5/weights cases, extract model config and tensor group paths, and verify missing members safely. |
| [nnabla](FORMAT-nnabla.md) | `yannt-8xu` | Protobuf/HDF5 adapter + NNB reader | Layout | 29 / 50 / 22 · **101** | Verify NNP and text graphs plus HDF5/protobuf parameters, then generate and cover verified NNB framing. |
| [mlnet](FORMAT-mlnet.md) | `yannt-gyz` | ZIP adapter + binary member reader | Layout | 29 / 49 / 20 · **98** | Map Model.key headers, chain scopes and supported transforms, then resolve string/column tables and predictor tensor ranges. |

### Day 3 · 570k tokens

| Format | Beads | Starting point | Model profile | Evidence / build / verify · total k | Remaining work and exit evidence |
| --- | --- | --- | --- | ---: | --- |
| [jax-export](FORMAT-jax-export.md) | `yannt-fk5` | FlatBuffers-to-MLIR adapter | Adapter | 24 / 26 / 17 · **67** | Generate Exported buffers, settle dtype mapping, and hand the bounded StableHLO module to MLIR. |
| [litertlm](FORMAT-litertlm.md) | `yannt-6za` | FlatBuffers section adapter | Adapter | 25 / 33 / 19 · **77** | Generate a producer fixture, verify alignment and section digests, and route TFLite, SentencePiece and weight sections through bounded readers. |
| [mxnet](FORMAT-mxnet.md) | `yannt-9a5` | JSON + new NDArray stream | Layout | 26 / 48 / 20 · **94** | Verify named param framing and sparse/version variants, then group Symbol+params and the MAR archive. |
| [tvm](FORMAT-tvm.md) | `yannt-dvi` | JSON + native/binary adapters | Layout | 32 / 53 / 22 · **107** | Build JSON/params/tar fixtures, verify NDArray stream and ELF-embedded parameter spans, and account for unsupported native platforms. |
| [hickle](FORMAT-hickle.md) | `yannt-8un` | HDF5 adapter | Finish | 12 / 17 / 14 · **43** | Verify root conventions and dataset paths on v4/v5, preserve pickle-fallback bytes as opaque, and test file routing. |
| [flux](FORMAT-flux.md) | `yannt-72m` | BSON adapter | Adapter | 22 / 26 / 17 · **65** | Verify modern Julia Flux array/type tags and project bounded tensor paths from BSON without loading Julia objects. |
| [rknn](FORMAT-rknn.md) | `yannt-3m0` | Shipped schema only + new envelope | Complex | 41 / 53 / 23 · **117** | Reuse the shipped FlatBuffers schema, verify outer header and JSON trailer, and locate plaintext weights. Preserve encrypted variants as opaque. |

### Day 4 · 569k tokens

| Format | Beads | Starting point | Model profile | Evidence / build / verify · total k | Remaining work and exit evidence |
| --- | --- | --- | --- | ---: | --- |
| [circle](FORMAT-circle.md) | `yannt-w9g` | TFLite-derived FlatBuffers adapter | Adapter | 26 / 24 / 16 · **66** | Generate a CIR0 sample, validate signed dtypes and external buffers, and preserve unverified Huffman payloads. |
| [tosa](FORMAT-tosa.md) | `yannt-71z` | FlatBuffers adapter | Adapter | 23 / 24 / 16 · **63** | Generate versioned fixtures, verify the Attribute union and tensor references, and distinguish TOSA files from textual MLIR. |
| [xmodel](FORMAT-xmodel.md) | `yannt-p2y` | Protobuf adapter | Adapter | 22 / 25 / 17 · **64** | Pin the schema and distinguish TensorFlow-like protobuf, map nested subgraphs, and expose proven tensors plus opaque DPU code spans. |
| [hailo](FORMAT-hailo.md) | `yannt-9ry` | Protobuf/section adapter | Layout | 29 / 47 / 20 · **96** | Verify HEF headers/schema and HN graph metadata. DFC access gates generating and verifying HAR archive variants. |
| [nnef](FORMAT-nnef.md) | `yannt-b0e` | New text/variable reader | Layout | 28 / 46 / 20 · **94** | Parse graph grammar and quantization metadata, validate .dat element storage, and group values in directories and tar archives. |
| [nnc](FORMAT-nnc.md) | `yannt-9kz` | New NNR reader + FlatBuffers reuse | Complex | 45 / 52 / 22 · **119** | Discriminate MPEG NNR and vendor ENNC/NCP, verify generated NNR units, and map bounded payloads. DeepCABAC and vendor evidence gate full tensor decoding. |
| [tensorrt](FORMAT-tensorrt.md) | `yannt-1b9` | New envelope reader | Evidence-limited | 35 / 16 / 16 · **67** | Validate ptrt headers and Ultralytics metadata with versioned specimens. GPU/toolchain and independent layout evidence gate opaque engine bodies. |

### Day 5 · 571k tokens

| Format | Beads | Starting point | Model profile | Evidence / build / verify · total k | Remaining work and exit evidence |
| --- | --- | --- | --- | ---: | --- |
| [onednn](FORMAT-onednn.md) | `yannt-brz` | JSON graph adapter | Schema | 11 / 18 / 10 · **39** | Verify two dump versions, discriminator and port/layout mapping, then expose graph and provenance. |
| [onnx](FORMAT-onnx.md) | `yannt-zjv` | Dedicated protobuf config/view | Layout | 28 / 53 / 23 · **104** | Refresh IR/schema and packed types, resolve external data, and verify typed initializers, nested graphs/functions and protobuf resume regressions. |
| [tf](FORMAT-tf.md) | `yannt-bgf` | Protobuf graph + existing checkpoint/event adapters | Complex | 39 / 72 / 26 · **137** | Wire GraphDef, MetaGraphDef and SavedModel schemas and project scoped graphs. Reuse V1/V2 checkpoint and TFRecord handoffs and verify cross-artifact routing. |
| [caffe2](FORMAT-caffe2.md) | `yannt-az0` | Binary/text protobuf adapter | Adapter | 22 / 33 / 18 · **73** | Pair predict/init nets by blob name, expose nonpacked repeated weights and graph edges, and separate ambiguous protobuf probes. |
| [executorch](FORMAT-executorch.md) | `yannt-6zu` | FlatBuffers + segment adapter | Layout | 29 / 53 / 22 · **104** | Validate ET12 and constant segments, map tensor ranges and operator/subgraph references, and expose bounded delegate payloads. |
| [armnn](FORMAT-armnn.md) | `yannt-dq9` | FlatBuffers adapter | Schema | 18 / 22 / 12 · **52** | Produce an ARMN fixture, pin the schema, check unions and inline constants, and expose tensor and graph ranges. |
| [acuity](FORMAT-acuity.md) | `yannt-dbh` | JSON adapter | Adapter | 24 / 24 / 14 · **62** | Confirm graph variants and probe collisions, project edges and names, inventory weight and quantization companions. Licensed Acuity toolkit gates full companion decoding. |

### Day 6 · 570k tokens

| Format | Beads | Starting point | Model profile | Evidence / build / verify · total k | Remaining work and exit evidence |
| --- | --- | --- | --- | ---: | --- |
| [caffe](FORMAT-caffe.md) | `yannt-jpb` | Binary/text protobuf adapter | Schema | 14 / 22 / 13 · **49** | Pin NetParameter and text parity, map blobs and layers, then smoke-test the HDF5 weight variant through the existing reader. |
| [mediapipe](FORMAT-mediapipe.md) | `yannt-yr5` | ZIP/protobuf adapter | Adapter | 20 / 25 / 17 · **62** | Ship CalculatorGraphConfig descriptors, map text/binary graph wiring, and verify bounded .task model and metadata children. |
| [mslite](FORMAT-mslite.md) | `yannt-9vm` | FlatBuffers adapter | Adapter | 25 / 26 / 17 · **68** | Verify schema versions and the large primitive union, test tensor offsets/sidecars, and retain encrypted or obfuscated branches as bounded evidence. |
| [pytorch](FORMAT-pytorch.md) | `yannt-7ay` | Dedicated ZIP/pickle parser | Complex | 42 / 73 / 28 · **143** | Fix stride/storage offsets, shared storages and checkpoint walks, then verify new dtypes and legacy streams against CPU oracles. |
| [tnn](FORMAT-tnn.md) | `yannt-4nf` | New text/binary paired reader | Layout | 28 / 48 / 20 · **96** | Walk complete resource fixtures, map per-layer binary weights and text graph connectivity, and test both header versions. |
| [xgboost](FORMAT-xgboost.md) | `yannt-34x` | JSON/UBJSON adapter + legacy reader | Adapter | 23 / 34 / 18 · **75** | Match JSON and UBJSON tree arrays, verify legacy binf and detect text dumps, then project feature/tree metadata. |
| [cambricon](FORMAT-cambricon.md) | `yannt-fl8` | New envelope reader | Evidence-limited | 42 / 18 / 17 · **77** | Map both observed signatures and bounded file structures, with evidence for any decoded sections. Closed Neuware/CNRT or fresh byte evidence gates broader payload coverage. |

### Day 7 · 571k tokens

| Format | Beads | Starting point | Model profile | Evidence / build / verify · total k | Remaining work and exit evidence |
| --- | --- | --- | --- | ---: | --- |
| [catboost](FORMAT-catboost.md) | `yannt-l9y` | FlatBuffers adapter | Adapter | 20 / 26 / 16 · **62** | Validate the CBM core and boosted-tree view, then map trailing CTR tables and supported feature variants. |
| [lightgbm](FORMAT-lightgbm.md) | `yannt-e69` | New text reader | Schema | 13 / 24 / 12 · **49** | Verify tree_sizes, categorical splits and leaf edges, expose the text model and the bounded pickle-embedded text variant. |
| [espresso](FORMAT-espresso.md) | `yannt-1bv` | JSON + binary companion reader | Adapter | 23 / 32 / 19 · **74** | Join .net/.shape/.weights, prove blob extents and alignment, and surface binary pbze as codec-dependent until LZFSE is available. |
| [barracuda](FORMAT-barracuda.md) | `yannt-kyi` | New binary reader | Layout | 23 / 44 / 18 · **85** | Finish the v16 layer and weight walk, verify later padding and metadata, and test half-weight variants. |
| [ncnn](FORMAT-ncnn.md) | `yannt-c94` | New text/binary paired reader | Complex | 35 / 60 / 24 · **119** | Build text/binary param fixtures and per-layer weight ordering, verify BF16/quantized flags and map graph plus lazy tensor extents. |
| [openvino](FORMAT-openvino.md) | `yannt-yzn` | XML/binary adapter | Layout | 24 / 47 / 20 · **91** | Verify IR v10/v11 tensor offsets and control-flow graphs, pair .bin data, and retain unsupported compiled plugin blobs as separate scope. |
| [qnn](FORMAT-qnn.md) | `yannt-pok` | JSON/tar adapter + context envelope | Layout | 30 / 41 / 20 · **91** | Map converter graph and raw tensor companions, then validate a real context binary header. Undocumented context payload remains evidence-dependent. |

### Day 8 · 568k tokens

| Format | Beads | Starting point | Model profile | Evidence / build / verify · total k | Remaining work and exit evidence |
| --- | --- | --- | --- | ---: | --- |
| [coreml](FORMAT-coreml.md) | `yannt-xqj` | Protobuf/package adapter | Layout | 34 / 62 / 24 · **120** | Wire the model oneofs and package manifest, validate aligned weight.bin blob references, and use the Espresso adapter where applicable. Encrypted compiled variants stay bounded. |
| [flax](FORMAT-flax.md) | `yannt-1mn` | MessagePack + OCDBT/Zarr adapter | Layout | 24 / 50 / 22 · **96** | Decode ext ndarray/scalar/complex variants and sharded state dicts, then resolve Orbax PyTree metadata over verified snapshot arrays. |
| [transformers](FORMAT-transformers.md) | `yannt-tpl` | JSON/shard-routing adapter | Adapter | 18 / 28 / 17 · **63** | Resolve configs, tokenizer/model references and sharded weight routing after Safetensors and PyTorch discriminator work. |
| [torch](FORMAT-torch.md) | `yannt-u4c` | New Lua serialization reader | Complex | 39 / 61 / 23 · **123** | Verify binary/ASCII encodings and object references, then expose typed storage, tensor ranges and bounded module graph views. |
| [lasagne](FORMAT-lasagne.md) | `yannt-tyo` | Pickle/joblib adapter | Adapter | 26 / 21 / 14 · **61** | Resolve the legacy nolearn fixture and approved scope, then project layer links and parameter references from the static tree. |
| [dot](FORMAT-dot.md) | `yannt-bxi` | Text graph reader | Schema | 10 / 14 / 10 · **34** | Verify ONNX and Torch exporter output and cover graph identification, edge projection and supported grammar. |
| [snapml](FORMAT-snapml.md) | `yannt-ib5` | Protobuf wire adapter | Evidence-limited | 39 / 18 / 14 · **71** | Get a Lens Studio .dnn fixture, distinguish other .dnn payloads and validate schema fields. Only evidence-backed fields enter the first parser. |

### Day 9 · 569k tokens

| Format | Beads | Starting point | Model profile | Evidence / build / verify · total k | Remaining work and exit evidence |
| --- | --- | --- | --- | ---: | --- |
| [dlc](FORMAT-dlc.md) | `yannt-wqh` | ZIP/FlatBuffers adapter | Layout | 26 / 48 / 20 · **94** | Validate Qualcomm SNPE/QAIRT v3/v4 schemas and parameter locations, then expose quantization, cache and nested model ranges. |
| [kann](FORMAT-kann.md) | `yannt-75s` | FlatBuffers adapter | Schema | 12 / 20 / 12 · **44** | Pin KaNN schema and license, verify the zoo graph, map tensor bytes, and repair the Kalray identification metadata. |
| [espdl](FORMAT-espdl.md) | `yannt-3fk` | FlatBuffers + envelope adapter | Adapter | 28 / 28 / 18 · **74** | Generate plaintext EDL2 and package fixtures, validate inner offsets and package hashes, and inventory encrypted variants as opaque. |
| [mindir](FORMAT-mindir.md) | `yannt-5ef` | Protobuf adapter | Adapter | 25 / 26 / 16 · **67** | Generate a plaintext MindIR model and external-data companion, pin the descriptor and compare tensor/graph views. |
| [kmodel](FORMAT-kmodel.md) | `yannt-6qj` | New binary reader | Layout | 34 / 55 / 23 · **112** | Verify V3/V4/V7 layouts, map tensor sections and supported StackVM ops, and preserve closed backend payloads. |
| [tengine](FORMAT-tengine.md) | `yannt-app` | New offset-table reader | Layout | 30 / 42 / 19 · **91** | Get or build a tm2 sample, verify header padding and relative offsets, then map graph, weights and hostile ranges. |
| [vnnmodel](FORMAT-vnnmodel.md) | `yannt-dfh` | New section reader | Evidence-limited | 42 / 27 / 18 · **87** | Verify the prefixed records and tensor/kernel extents on public specimens. A closed JOYY SDK or fresh evidence gates backend payload semantics. |

### Day 10 · 570k tokens

| Format | Beads | Starting point | Model profile | Evidence / build / verify · total k | Remaining work and exit evidence |
| --- | --- | --- | --- | ---: | --- |
| [mnn](FORMAT-mnn.md) | `yannt-0z8` | Dedicated FlatBuffers view | Adapter | 22 / 31 / 20 · **73** | Refresh the shipped schema, verify sidecar offsets and IDST quantization, and correct subgraph/control-flow projection. |
| [megengine](FORMAT-megengine.md) | `yannt-p02` | FlatBuffers + pickle adapter | Adapter | 26 / 33 / 19 · **78** | Verify current and older dump schemas, parameter ranges and packed model framing, and qualify pickle specialization. |
| [sklearn](FORMAT-sklearn.md) | `yannt-gqv` | Pickle/joblib adapter | Adapter | 20 / 32 / 18 · **70** | Reuse the real LinearRegression fixture for static estimator, parameter and array views, then verify selected scipy/hmmlearn variants. |
| [cntk](FORMAT-cntk.md) | `yannt-upe` | New legacy reader + protobuf adapter | Layout | 36 / 62 / 22 · **120** | Get both producer samples, implement v2 Dictionary/NDArrayView first, then the verified BCN v1 record subset. |
| [om](FORMAT-om.md) | `yannt-k25` | Dedicated partial parser | Complex | 45 / 49 / 23 · **117** | Obtain an atc sample, verify IMOD/PICO and partition widths, repair embedded ModelDef bounds and map verified weight/task/flow regions. |
| [uff](FORMAT-uff.md) | `yannt-e3l` | Binary/text protobuf adapter | Adapter | 22 / 23 / 16 · **61** | Validate the weighted binary fixture and reconstructed schema against text, then separate UFF graph identity from TensorRT engines. |
| [imgdnn](FORMAT-imgdnn.md) | `yannt-1pb` | New identification path | Evidence-limited | 32 / 8 / 11 · **51** | Find a real IMGDNN sample and measure the magic and file extent. Confirm identify-only scope or obtain SDK/layout evidence for payload work. |
