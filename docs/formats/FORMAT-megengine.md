# FORMAT: megengine

Status: graph   Updated: 2026-12-22
(identified = tiny public samples fingerprint-checked on first/last 4 KiB; nothing else confirmed on bytes)
Blocked: none (dump format needs only the existing FlatBuffers parser plus shipped schemas; the pickle variants need the existing pickle parser)
Producer(s): MegEngine (Megvii, Apache-2.0) `megengine.jit.trace.dump` (graph dumps, FBS v1/v2), `megengine.save` / `megengine.traced_module` (pickles), MegEngine Lite `pack_model_and_info.py` (packed model)        Extensions: .mge (also .tm, .pkl)        Backlog: TASK-45

Resolution (what the task/ident entries mean): "MegEngine" is not one file
format. Four distinct file artifacts share the names, and `.mge` is used for
more than one of them:

1. **Graph dump, FBS v2** (the default of open-source MegEngine; `.mge`):
   an optional `mgbtest0` test-data prefix, then a size-prefixed FlatBuffer
   with file identifier `mgv2` (E5-ish, checked on bytes, see Inferences).
2. **Graph dump, FBS v1** (older, `.mge`): fourcc `MGBC` (or `MGBS` for
   models dumped with compat 8.14) + offset + tensor blobs + a size-prefixed
   FlatBuffer with identifier `mgb1` (source-stated, not checked on bytes).
3. **TracedModule pickle** (`.tm`, also `.pkl`): a plain Python pickle of
   `megengine.traced_module.TracedModule` (graph of Python-level
   expressions plus parameters).
4. **State-dict / tensor pickle** (`.pkl`, and `.mge` in MegEngine's own
   tests): `megengine.save` is a thin wrapper of `pickle.dump`.
5. **MegEngine Lite packed model** (any extension): the 12-byte tag
   `packed_model` + a FlatBuffer `PackModel` that wraps a bare dump,
   optional JSON info and a decryption-method name.
   (Items 1-2 are the "MegBrain/`mgb` serialization" the task mentions.)

Corrections to `ident/extensions.py` (entry `megengine`, l.417-427): its note
"Python pickle JSON + weights" is wrong for `.mge` dumps (FlatBuffers, no JSON,
no pickle; the only pickle inside is the `user_info` string, a pickled
Python object, see below). `.tmodel` in the task text does not exist in any
source read; the extension is `.tm`. The ident extension lists for `numpy`
(`.mge`, l.550) and `pickle` (`.mge`, l.631) also claim `.mge`, so ident must
tell the dump, the pickle checkpoint and a numpy file apart by content.

Priority note: Phase A: status=identified schema=official netron=yes samples=public blockers=none family=FlatBuffers effort=M

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| https://github.com/MegEngine/MegEngine `src/serialization/impl/schema_v2.fbs` (raw, accessed 2026-12-04) | official | FBS v2 schema: `file_identifier "mgv2"` (l.8), `root_type Model` (l.234); tables Tensor, Operator, MiddleTensor, OutputVar, OutputAlias, Metadata, Model | Apache-2.0. Includes `dtype.fbs`, `opr_param_defs.fbs`, `mgb_opr_param_defs.fbs`, `mgb_cpp_opr.fbs` (l.1-4) |
| same repo `src/serialization/impl/schema.fbs` | official | FBS v1 schema: `file_identifier "mgb1"` (l.8), `root_type Graph` (l.178) | Apache-2.0 |
| same repo `src/serialization/impl/dtype.fbs` | official | `DTypeEnum` (Float32 ... QuantizedS1, Complex64), `LinearQuantizationParam` (float scale, ubyte zero_point), `DType` | Netron's copy stops at QuantizedS1 (=20); upstream adds `Complex64` after it |
| same repo `src/serialization/impl/serializer_oss.cpp` l.1-10, 328-345, 871-905 | official | v1 layout: dump layout comment; MGB magic; 8-byte FeatureBits (only for `MGBC`); 4 reserved; u64 offset-to-fbs measured from tensor start; size-prefixed Graph | |
| same repo `src/serialization/impl/serializer_oss_common.h` l.11-17 | official | `MGB_VERSION = (MAJOR*1000+MINOR)*100+PATCH`; `MGB_MAGIC = 0x4342474D` ("MGBC" as little-endian bytes), `MAGIC_V0 = 0x5342474D` ("MGBS") | |
| same repo `src/serialization/impl/serializer_oss_v2.cpp` l.375-385, 861-873, 915-921 | official | v2: `FinishSizePrefixed(..., ModelIdentifier())`; `mge_version`/`model_version` written and checked on load; `is_fbs_v2_file` reads 25 bytes and checks the identifier after the 4-byte size prefix | |
| same repo `src/serialization/impl/serializer.cpp` l.121-169 | official | `GraphDumpFormat` FLATBUFFERS / FLATBUFFERS_V2 selection; format identification by trying v1 then v2 | |
| same repo `imperative/python/megengine/jit/tracing.py` l.1124-1130, 1186-1190, 1330-1355 | official | `dump(dump_format=None, model_version=2, compat_older_version)`; `mgbtest0` + u32 test-case count written before the dump when `input_data` is given; `metadata.user_info = pickle.dumps(user_info)` | |
| same repo `imperative/python/megengine/serialization.py` l.9, 63-69, 114-187 | official | `megengine.save`/`load` wrap `pickle.dump`/`pickle.load` | |
| same repo `imperative/python/megengine/traced_module/traced_module.py` l.2279-2286 | official | TracedModule `__getstate__` adds `dump_info` = {version, register_type, ...} | |
| same repo `lite/src/parse_model/model_parser.cpp` l.9-41, 105-156; `model_parser.h`; `pack_model.fbs`; `lite/tools/pack_model/pack_model_and_info.py` l.114 | official | Lite packed model: tag `packed_model`, then `PackModel` FlatBuffer (no file identifier); bare model = no tag; decryption method name (`NONE` or registered) | |
| Netron `source/megengine.js` l.7-33 (match), 37-60 (open), 126-...; `source/megengine-schema.js` (2429 lines); `source/megengine-metadata.json` (op metadata) | third-party reader (MIT, Lutz Roeder; commit dd82f5d) | Detection: `mgbtest0` skip 12; size == len-4; FlatBuffer identifier `mgv2`; legacy tags `mgb0001`, `mgb0000a`, `MGBS`, `MGBC` (recognised but rejected as unsupported, l.28-33, 54); `.tm` detected as pickle class `megengine.traced_module.traced_module.TracedModule` (l.35-38) | Marked "Experimental" (l.1). Netron's schema `Model.identifier` says `mge2` (megengine-schema.js, near l.2410) but its matcher uses `mgv2` (megengine.js l.18); upstream says `mgv2`, and sample bytes agree with `mgv2` |
| Netron `test/models.json` l.3240-3290 | third-party | public sample list (see Samples) | |
| https://www.megengine.org.cn/ , https://github.com/MegEngine/MegEngine | official | project home | |

Netron has a reader (`source/megengine.js`) and a bundled FlatBuffers schema
(`source/megengine-schema.js`, v2 only). Netron does not read v1 (`MGBC`/`MGBS`)
dumps, Lite packed models, or `mgb0001`/`mgb0000a`.

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| legacy `mgb0001`/`mgb0000a` | old MegBrain | Only named in Netron (megengine.js l.28); not found in the open repo (grep of the files read) -> unconfirmed | none |
| FBS v1 (`MGBS`, compat-8.14 dump) | MegEngine <= 8.14 line | no FeatureBits field (serializer_oss.cpp l.331-337) | none public found |
| FBS v1 (`MGBC`) | MegEngine 8.x-1.x with `dump_format=FBS` | adds 8-byte FeatureBits (reserved, zero) | none public found |
| FBS v2, `model_version` 1/2 | MegEngine >= ~1.11 (default) | `model_version` doc: "v1: the original fbs serialization version, v2: support backward and poor forward compatibility" (schema_v2.fbs l.200-203); `Operator.opr_version`, `type_id`, `additional_params`, `custom_data` | test.mge: mge_version 101101 (=1.11.1), model_version 2; add_with_data.mge: 101200 (=1.12.0), model_version 2 (checked on bytes) |
| TracedModule pickle | 1.10.0, 1.12.2 (Netron test names) | `dump_info["version"]` = MegEngine `__version__` | not downloaded (see Samples) |

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| test.mge | 4b077ecadaf111f2a90ad290d9c65c11efa2455d7041a69a964469f3230c5b97 | 1176 B | FBS v2, mge 1.11.1 | https://github.com/lutzroeder/netron/files/10379177/test.mge.zip (zip 698 B; Netron issue #607, test/models.json l.3285) | uploader-supplied, no license stated | unknown (contributor) |
| add_with_data.mge | dca1451606b09b79363e605eca41f345d6ccdae20da155f42cf5e4ce802e69b5 | 1172 B | `mgbtest0` + FBS v2, mge 1.12.0 | https://github.com/lutzroeder/netron/files/10529167/add_with_data.mge.zip (739 B; test/models.json l.3240) | uploader-supplied | `trace.dump(..., input_data=...)` (the `mgbtest0` prefix comes from tracing.py l.1334-1337) |
| tensor_v1_1.mge | 8e467e551f08684833c11e5c6d5dfa294dca24d8e91cefab07b7725a307f1e59 | 275 B | pickle (protocol 4) of `megengine.tensor.Tensor` | https://raw.githubusercontent.com/MegEngine/MegEngine/master/imperative/python/test/unit/core/tensor_v1_1.mge | Apache-2.0 (repo) | `megengine.save` |
| mnist_model_with_test.mge | (not hashed; only first/last 4 KiB read) | 1,568,739 B | pickle protocol 4 checkpoint | https://raw.githubusercontent.com/MegEngine/MegEngine/master/imperative/python/test/integration/mnist_model_with_test.mge | Apache-2.0 (repo) | `megengine.save` |
| mobilenetv1.tm, shufflenet_v2_x1_0.tm, mge_duplicate_value.tm, mobilenetv3-large.mge, shufflenetv2.mge | not fetched (size unknown, zips on GitHub) | ? | per Netron `format` field: TracedModule 1.10.0 / 1.12.2; Mge v2 | Netron test/models.json l.3247-3290 | uploader-supplied | unknown |

No local samples under `tests/data` / `tests/labs` (name search for `*.mge`,
`*.tm`, `*.mdl`). Producer for small controlled samples:
`megengine` Python wheel (CPU), `trace(...).dump("m.mge", ...)`; Lite packer:
`lite/tools/pack_model/pack_model_and_info.py`. Samples stay local; the files
were fetched into the scratchpad only.

## Schema and family
- Schema: **official** (Apache-2.0, FlatBuffers `.fbs`). `schema_v2.fbs` and
  `schema.fbs` are in the repo; `opr_param_defs.fbs` is *generated at build
  time* from `dnn/scripts/opr_param_defs.py`, but a frozen copy of the v2 set
  (schema_v2, dtype, mgb_opr_param_defs, opr_param_defs ~61 KB, mgb_cpp_opr)
  is in the repo at `ci/compatibility/fbs/V2-backup/` (tree listing,
  accessed 2026-12-04). Shippable (Apache-2.0, keep NOTICE/license);
  Netron's JS schema is an unneeded second copy. The Lite `pack_model.fbs` is
  also official. Shipped copy would go beside `data/fbs/{tflite,mnn,rknn}`.
- Netron reader: yes (`source/megengine.js`, v2 and TracedModule pickle only).
- Family (§4 catalog): FlatBuffers (v2 dump, Lite `PackModel`); copy
  `lazy/flatbuffers`. v1 is "FlatBuffers after a small fixed header and a
  tensor-blob region" (no exact catalog row; closest FlatBuffers). `.tm`/`.pkl`
  go to `lazy/pickle`.

## Identification
- Magic / signature (E4 for v2 first row, on two samples; the rest source-stated):
  - v2 dump: u32 LE size prefix == file length - 4 at 0; root-offset u32 at 4;
    ASCII `mgv2` at 8. With test data: `mgbtest0` at 0, u32 count at 8,
    then the same size-prefixed buffer from 12 (size at 12, identifier at 20);
    the buffer does not reach EOF (test data follows).
  - v1 dump: ASCII `MGBC` (bytes 4D 47 42 43) or `MGBS` at 0; `mgb1` expected at
    (tensor-region end + 8) inside the size-prefixed Graph (unconfirmed).
  - Lite packed: ASCII `packed_model` at 0 (12 bytes), FlatBuffer root
    offset at 12, no identifier.
  - Pickle (`.tm`, `.pkl`, `.mge` state dicts): `80 <proto>` at 0 (observed
    `80 04 95 <u64 frame len>` for protocol 4), ends with `2E` STOP.
- Cheap structural checks (<= 4 KiB head): v2 `size == len-4` (when no
  `mgbtest0` prefix), root offset < size, vtable parses, `mge_version` and
  `model_version` read at vtable slots 0/1 (observed 101101/2 and 101200/2).
  Pickle: after parsing, a TracedModule is recognised by class
  `megengine.traced_module.traced_module.TracedModule` (Netron l.35-38);
  static scan of GLOBAL/STACK_GLOBAL names in the first KiB is a cheap
  weak signal (`megengine.tensor`, `net_init`-like keys, observed).
- Distinguish from: other FlatBuffers (identifier at 4 for ordinary,
  but here at 8 because of the size prefix); NumPy/`.pkl` files sharing the
  extension (ident lists `.mge` under numpy and pickle too, l.550/631);
  MNN/TFLite (different identifier). Zip is not involved.
- Probe design: Rank.MAGIC for `mgv2`@8 / `mgbtest0`@0 / `MGBC`/`MGBS`@0 /
  `packed_model`@0; Rank.STRUCTURE for pickle with MegEngine class names;
  Rank.EXTENSION for bare `.mge`/`.tm`. Weak signals: size-prefix equals
  length-4, extension `.mge`.

## File map
Not covered in breadth pass beyond what sources state (unconfirmed except
where marked).

v2 dump (checked on two samples, region boundaries only):
| Offset | Length | Name | Type/Encoding | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| 0 | 12 | `mgbtest0` + u32 count (only with test data) | ASCII + u32 | E4 (sample 2) | no |
| 0 or 12 | 4 | size prefix = N | u32 LE | E4 | no |
| +4 | N | FlatBuffer `Model` (identifier `mgv2` at +8) | FlatBuffers | E4 (tile: test.mge 4+1172 = EOF 1176) | no |
| after | rest | test data (add_with_data: 400 B after 772) | unknown, written by tracing.py l.1371+ | E1 | no |

v1 dump (source-stated, unconfirmed): fourcc u32 | [FeatureBits u64, `MGBC` only]
| reserved u32 = 0 | offset_to_fbs u64 | tensor blobs | size-prefixed `Graph`
(serializer_oss.cpp l.1-10, 328-345, 871-905). Header is 24 B for `MGBC`, 16 B
for `MGBS`; offset is measured from the end of the header (tensor start).

## Structures
Per `schema_v2.fbs` (official; field layout from the `.fbs`, not byte-verified
beyond the Model slots 0-1 seen on bytes):
- `Model`: mge_version u32, model_version u32, oprs [Operator],
  middle_tensors [MiddleTensor], output_vars_idx [OutputVar],
  output_alias [OutputAlias], nr_shared_tensor u32, metadata Metadata (l.208-232).
- `Operator`: type string, type_id u64, name, param (union OperatorParam),
  additional_params, inputs [u32], outputs [u32] (ids into `middle_tensors`),
  comp_node, output_dtype, tensors [Tensor], opr_version, priority, custom_data
  [Blob] (l.150-181).
- `Tensor`: name, shape [u32], comp_node, dtype, format (union: Default /
  Image2DPacked / LowbitsAligned), data [ubyte] (schema_v2.fbs, Tensor table).
- `Metadata`: is_valid, graph_modified, optimize_options u64, user_info string
  (a pickled Python object: samples end with `80 04 4E 2E`, i.e. pickle of
  `None`, consistent with tracing.py l.1331).
Lite `PackModel` (pack_model.fbs): models [Model{header{name,
info_decryption_method, info_parse_method, model_decryption_method,
info_cache_parse_method, is_fast_run_cache}, info{data, algo_policy,
binary_cache}, data{data}}]; loader asserts exactly one model (model_parser.cpp l.28).

## Tensors
- v2: constants live inline in `Operator.tensors[].data` (ImmutableTensor /
  `MultipleDeviceTensor*Holder` oprs); per-op `middle_tensors` entries carry
  name/shape/dtype only (no data). Data is a FlatBuffers byte vector, so
  offset+length are resolvable from the buffer (no external base offset).
- v1: tensor blobs precede the Graph (`nr_shared_tensor`, shared tensors),
  referenced by the Graph's operators (unconfirmed detail).
- dtype (dtype.fbs): Float32, Uint8, Int8, Int16, Int32, IntB1, IntB2, IntB4,
  Byte, Float16, UintB4, Quantized8Asymm, QuantizedS32, QuantizedS8,
  Quantized4Asymm, QuantizedS4, QuantizedS16, BFloat16, Bool, Uint16,
  QuantizedS1, Complex64 (values 0..21, append-only per the file comment).
  Quantization is linear with a per-tensor `scale` (f32) and `zero_point`
  (u8, absent for symmetric); Netron reads these (megengine.js, `tensor.dtype.param`).
- Lowbit layouts: `LowbitsAlignedTensorFormat{size_nbits, align_size_in_bits}`
  and `Image2DPackedTensorFormat{align_axis}` change the byte length of
  4/2/1-bit tensors; rule not verified.
- Pickle variants: tensors are numpy arrays inside the pickle
  (`numpy.core.multiarray._reconstruct` opcodes seen in mnist sample head).

## Graph
- Operator-list graph (v2/v1): `oprs` in topological order; edges are
  integer ids into `middle_tensors` (`inputs`, `outputs`); graph outputs are
  `output_vars_idx[].compact_id`; graph inputs are `Host2DeviceCopy` oprs
  (observed: test.mge has 5 `Host2DeviceCopy` + `Subtensor`; add_with_data.mge has
  `Host2DeviceCopy`, `ImmutableTensor`, `Elemwise`). Single graph, no subgraphs known; control flow oprs not
  checked. Netron derives names from `middle_tensors[id].name` (l.~370-410).
- Op type is a string (`Operator.type`) with `opr_version`; `param` union
  member names the operator parameter table (e.g. Convolution, Elemwise)
  with enums from `opr_param_defs.fbs`; Netron's `megengine-metadata.json`
  gives human attribute descriptions.
- TracedModule `.tm`: a different, Python-level graph (`argdef_graph_map` of
  `InternalGraph` with `_exprs` (CallMethod / CallFunction / Apply / GetAttr),
  `_inputs`/`_outputs`; Netron megengine.js l.~95-300). Tensor weights are
  pickled `Parameter`/`Tensor` objects inside module states.

## Provenance metadata
v2 `Model.mge_version` (decoded as `MGB_VERSION`; 101101 -> 1.11.1,
observed), `Metadata.user_info` (pickle), `optimize_options`, `graph_modified`;
TracedModule `dump_info["version"]`; Lite packed `header.name` and info JSON
(parse method name). Checkpoint pickles may embed device names
(mnist sample tail: `GeForce RTX 2080 Ti`).

## Companion files and dependencies
Lite packed models may carry an encrypted model and/or info payload
(`model_decryption_method` other than `NONE`, e.g. AES/RC4 registered by the
host application; keys are supplied by the application, not in the file) ->
treat as encrypted/opaque and record on TASK-8, never attempt key recovery.
No containers needed that pparse lacks: FlatBuffers and pickle parsers
exist (`lazy/flatbuffers`, `lazy/pickle`); no `pparse-cont:` task created.
`mgbtest0` test data and the Lite info JSON are embedded-data regions.

## Schemas
None shipped yet. To ship (Phase E): V2-backup `schema_v2.fbs`, `dtype.fbs`,
`mgb_opr_param_defs.fbs`, `opr_param_defs.fbs`, `mgb_cpp_opr.fbs` (check the
backup against the current `schema_v2.fbs`: sizes differ, 5344 vs 5440 B, and
Netron's schema lacks Complex64) plus `schema.fbs` for v1 and `pack_model.fbs`.

## Inferences
| Claim | Evidence | Counter-evidence checked |
| --- | --- | --- |
| test.mge and add_with_data.mge are FBS v2 dumps; identifier is `mgv2` at offset 8 (20 with `mgbtest0` prefix) | E4: size prefix 1172 = len-4 (test.mge, offset 0); in add_with_data size 756 at offset 12, buffer ends at 772, 400 B test data follow; vtable slot parse gives model_version 2 and plausible mge_version 101101/101200; oprs decode to `Host2DeviceCopy`..., `Subtensor`/`Elemwise` strings | Netron schema file says `mge2`; upstream .fbs l.8 and bytes say `mgv2` |
| `mnist_model_with_test.mge` and `tensor_v1_1.mge` are pickles, not graph dumps | E3: head `80 04 95 <frame>`, GLOBAL names `collections.OrderedDict`, `numpy.core.multiarray._reconstruct`, keys `bn0.weight`, `conv0.weight`, `net_init`; tail ends with `2E`; tensor_v1_1 names `megengine.tensor.Tensor` | A `.mge` extension does not imply FBS: the name `..._with_test` is misleading |
| v1 layout and magics (`MGBC`/`MGBS`) | E5-by-source-only (C++ reader); not on bytes: no v1 sample | none checked |

## Open questions / next session
- Obtain a v1 (`MGBC`) and a Lite packed sample; confirm header sizes (24/16 B) and `mgb1` position.
- What follows the FlatBuffer in `mgbtest0` files (400 B after the buffer, tracing.py l.1371+): layout of test-case tensors.
- `append_json`/`strip_info_file` dump options: does a JSON info get appended to dumps? (not read).
- Whether `opr_param_defs.fbs` V2-backup is current enough for 1.12+/1.13 dumps; per-op param tables (Convolution, ConvBias, Elemwise modes) are large.
- Legacy `mgb0001`/`mgb0000a`: Netron names them, open repo does not; probably pre-FBS, unverified.
- TracedModule `.tm`: confirm pickle opcode usage on a real file (size unknown); how weights pickle (numpy `_reconstruct` + raw bytes) interacts with pparse's pickle tensor view.
- Lowbit tensor byte-length rules and `Image2DPacked` format.
- Complex64 exists upstream but not in Netron's schema; older dumps never contain it.

## Test vectors
- test.mge (1176 B, sha256 above): prefix 1172 at 0, root offset 0x1c at 4, `mgv2` at 8, Model table at 32, vtable at 12 (slots 28,24,20,16,12,8,0,4), mge_version 101101, model_version 2, 6 oprs (5x Host2DeviceCopy, Subtensor), buffer ends at EOF (coverage of FlatBuffer region 100%; tensors/params not decoded).
- add_with_data.mge (1172 B): `mgbtest0` (0-8), count u32 = 1 (8), size 756 at 12, `mgv2` at 20, Model table at 44, vtable at 24, mge_version 101200, model_version 2, 3 oprs (Host2DeviceCopy, ImmutableTensor, Elemwise), FlatBuffer ends at 772, 400 B test data to EOF.
- tensor_v1_1.mge (275 B): pickle protocol 4, `megengine.tensor.Tensor`.

## Implementation (2026-12-22)

Code: `lazy/megengine/`, `view/megengine.py`, schemas in `data/fbs/megengine/`; CLI `pparse megengine view`.

- Confirmed on 4 public Netron dumps (MegEngine 1.10.0, 1.11.1, 1.12.0, one with `mgbtest0` data;
  `MEGENGINE_SAMPLE_DIR`, not committed): no dangling ids, constant byte lengths match shape x dtype.
- The shipped `schema.fbs` is the repository's frozen V2 set (identifier `mge2`); real dumps carry `mgv2`. The
  current `src/` schema needs a generated `opr_param_defs.fbs`; parameter types added after the backup stay
  unknown union tags.
- `additional_params` is a union vector: read as tags and raw offsets, not decoded.
- Lite packed (`packed_model` + `PackModel`) and v1 (`MGBC`/`MGBS`): **synthetic fixtures only**. The packed
  inner model is reported as an embedded region. v1 is header + opaque regions: no schema shipped.
- `.tm` / pickle `.mge` files are pickles and are left to the pickle parser.

Shared change needed for real dumps (`lazy/flatbuffers`): a non-UTF-8 string is returned as bytes (`user_info`
is a pickle), and vectors of unions no longer raise.
