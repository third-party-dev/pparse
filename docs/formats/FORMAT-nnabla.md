# FORMAT: NNabla

Status: tensors, graph, and metadata for NNP and NNB
Updated: 2026-12-23
Beads: `yannt-8xu`, `yannt-ar5`
Extensions: `.nnp`, `.nntxt`, `.prototxt`, `.protobuf`, `.h5`, `.nnb`

NNP is NNabla's ZIP distribution of protobuf text or binary and optional
HDF5 parameters. NNB is an independent NNabla C Runtime binary, written
by the converter for deployment.

## Sources

| Source | Authority and license | Use | Accessed |
| --- | --- | --- | --- |
| [NNabla data format](https://nnabla.readthedocs.io/en/latest/format.html) | Sony documentation, Apache-2.0 project | Supported physical representations and root message structure | 2026-12-15 |
| [NNabla 3bad668](https://github.com/sony/nnabla/tree/3bad668664c693a9df5528b676164ee5ff7975e2) | Official source, Apache-2.0 | `src/nbla/proto/nnabla.proto.tmpl`, `build-tools/code_generator/{functions,solvers}.yaml`, ZIP and HDF5 I/O in `get_file_handle.py`, NNB exporter in `nnablart/nnb.py`, and LeNet sample | 2026-12-15 |
| [C Runtime 3841b62](https://github.com/sony/nnabla-c-runtime/tree/3841b62cf2970d9a9ee69673b0bbfd8dfaf45c5a) | Official source, Apache-2.0 | `include/nnablart/network.h` defines NNB v2/v3, lists, variable records and numeric operator IDs | 2026-12-15 |
| NNabla 3bad668 `build-tools/code_generator/api_levels.yaml`, `python/src/nnabla/utils/converter/utils.py` | Official source, Apache-2.0 | API level -> `Name_argcode: function id` (levels 1-45, 262 ids); `type_to_pack_format` (l.207-221) and `get_api_level_info` (l.248-289) | 2026-12-23 |
| C Runtime 3841b62 `include/nnablart/functions.h` | Official source, Apache-2.0 | `*_local_context_t` structs: the runtime's field order for each function's arguments | 2026-12-23 |
| [Netron NNabla reader](https://github.com/lutzroeder/netron/blob/main/source/nnabla.js) | Independent reader, MIT | Text graph, name-based wiring and parameter companion lookup. Local checkout `dd82f5d` also contains the generated `nnabla-proto.js`. | 2026-12-04 |

The NNP family uses the existing ZIP, protobuf-text, binary protobuf and HDF5
parsers. The binary parser uses `data/proto/nnabla.proto` and
`data/proto/nnabla.pb`, rendered from the pinned Sony template and YAML
inputs and compiled with `protoc`. The package name `nnabla` is added for
descriptor lookup and has no wire effect. The C Runtime format uses
its published structures and an operator ID table derived from the
pinned C enum and function names. Netron has no NNB reader.

## Versions and identification

| Artifact | Evidence and probe |
| --- | --- |
| NNP archive `0.1` | ZIP local magic plus a directory with `nnp_version.txt` and a text or binary model member gives `STRUCTURE`. If the directory is unreachable, a leading stored version member and the `.nnp` suffix give `MAGIC`. The probe prints the version when it can read the leading version member. The ZIP wrapper version stays independent of protobuf schema revisions. |
| `.nntxt` and `.prototxt` | A text `network` or `parameter` field with NNabla identification evidence gives `STRUCTURE`. `.nntxt` alone gives `EXTENSION`. Generic protobuf text remains available for other inputs. |
| Binary `parameter.protobuf` | Root repeated parameter number 200 starts with tag `c2 0c` in the LeNet member. The tag plus canonical filename gives `MAGIC`. The explicit CLI can read binary `NNablaProtoBuf` from any `.protobuf` path. |
| NNB v2 and v3 | The first two u32 values are version and API level. The 56-byte header, plausible counts and indices, first index zero and exact size equation `56 + 4 * index_count + data_size` give `STRUCTURE`. `.nnb` alone gives `EXTENSION`. Canonical Sony fixtures were issued on little-endian Linux. An independent big-endian test exercises the native-order writer model. |

## NNP file map

Sony's [public LeNet NNP](https://github.com/sony/nnabla/blob/3bad668664c693a9df5528b676164ee5ff7975e2/mnist_nnp/lenet_010000.nnp)
has SHA-256 `06cf8b4498f8d968cb5738b9fd38d064fe08359b876af763fbf8ee0d33873f3c`
and is 86,886 bytes. The repo's Apache-2.0 license applies. The exact
training invocation for this example is unknown.

| Offset | Length | Contents | Evidence |
| ---: | ---: | --- | --- |
| 0 | 45 | ZIP local version header | E4 |
| 45 | 4 | `nnp_version.txt`, bytes `0.1\n` | E4 |
| 49 | 43 | ZIP local network header | E4 |
| 92 | 5,517 | Stored `network.nntxt`, parsed as protobuf text | E5 |
| 5,609 | 48 | ZIP local parameter header | E4 |
| 5,657 | 81,023 | Stored `parameter.protobuf`, parsed as binary protobuf | E5 |
| 86,680 | 184 | ZIP central directory, used by probe and container | E4 |
| 86,864 | 22 | ZIP EOCD | E4 |

The outer tree maps 86,680 of 86,886 bytes as local headers and recognized
members (99.76%). The remaining 206 bytes are one directory/footer opaque
range in the tree. Deflated ZIP entries use derived extractions and
stored entries use slices. Extra ZIP members are preserved as child
extractions and recorded with their compressed spans. Member fields use
offsets relative to their own extraction.

## NNP structures, tensors, and graph

The protobuf root fields are `version=1`, `global_config=2`,
`training_config=10`, `network=100`, `parameter=200`, `dataset=300`,
`optimizer=400`, `monitor=500`, and `executor=600`. Each parameter has
`variable_name=1`, `shape=20` with repeated int64 `dim=1`, float
`data=100`, and `need_grad=101`. In binary protobuf, float lane spans
can be packed length-delimited or individual fixed32 fields. The
parser leaves both variants unloaded and checks their lengths against
the enclosing message. Text parameters retain numeric literals in their
parse tree and the tensor view encodes values as float32 on request.
LeNet has eight packed parameters and shapes account for 80,768 raw
float32 bytes (E5).

HDF5 parameter paths are dataset paths without the leading slash. Dataset
dtype, shape and lazy storage come from the HDF5 parser. Dataset attributes
`index` and `need_grad` are read when present. The lab recreated the Sony
writer's HDF5 layout with h5py 3.16.0 using two LeNet arrays (E5).
For standalone text, scanner groups and the CLI use the canonical siblings
`parameter.protobuf` or `parameter.h5`, preferring verified protobuf when
both are present, and optionally `nnp_version.txt`. In the absence of tensor
data, declared parameter variables retain their shapes and a missing marker.

A `Network` has indexed variables and ordered functions. Functions refer
to variables by name in `input` and `output`, and contain named parameter
messages and context. The graph view uses executor, optimizer or monitor
bindings for graph inputs and outputs. For unbound networks it derives
endpoints from the functions. Repeat fields remain in the graph without
expanding loops. Edges identify each input slot, the variable and its
prior producer, and report unresolved input/output references. LeNet's
network `runtime` has 19 variables, 10 functions, input `x` and output `y`.
The observed batch dimension `-1` stays in variable shapes.
The view exposes archive and protobuf versions when present, plus the
global context. Per-function context and training and optimizer metadata
remain in the parsed protobuf documents.

## NNB structures, tensors, and graph

All offsets are extraction-relative except the index entries, which are
relative to the data area. The native-endian Sony writer emitted the
following verified layout on little-endian Linux (E4).

| Offset | Length | Contents |
| ---: | ---: | --- |
| 0 | 8 | u32 version and u32 API level |
| 8 | 40 | Five pairs of u32 count and index: buffers, variables, functions, inputs, outputs |
| 48 | 8 | u32 index count and u32 data size |
| 56 | `index_count * 4` | Monotone u32 memory offsets aligned to 4 bytes. Empty allocations can repeat offsets. |
| `56 + index_count * 4` | `data_size` | Indexed allocations, including record and integer-list tables, constants, and function argument tails |

A variable record is 20 bytes. At relative offsets 0, 4 and 8 it stores
the variable ID, dimension count and shape allocation index. At 12 it
stores the dtype in the low nibble and fractional bits in the high
nibble. Bytes 13–15 are alignment. At 16 a signed i32 is a constant
allocation index when nonnegative, or runtime buffer index
`-(data_index + 1)` when negative. Fixed I16 and I8 tensors retain their
fractional bits and expose stored integer codes. F32 and packed one-bit
SIGN have widths of 32 and 1. The SIGN view reports least-significant-bit
first, as written by the converter's bit reversal before packing.
Data spans are bounded by their allocations. The exporter uses buffer
sizes in elements in v2 and bytes in v3. The parser preserves the
stored values and file version.

The common function record has a u16 op ID and u16 implementation ID,
then ordered input and output count/index pairs. Variable references
are u32 indices. Op names come from the pinned runtime enum. The graph
uses the explicit network input/output lists. The NNB metadata
reports version, API level and byte order.

### Function arguments

The exporter (`nnablart/nnb.py` l.278-322) appends a function's arguments to
the 20-byte header in one `struct.pack(argcode, ...)` call, in **native**
mode, so a `B` before an `i` is followed by alignment bytes. The tail starts at
offset 20, which is 4-aligned. Argument codes come from `api_levels.yaml`
(`Name_argcode: id`). Each function id names exactly one code, so the op ID
alone fixes the layout; the file's API level is only a consistency check.
Pack letters (`type_to_pack_format`): `i` int64 or string choice (i32), `f`
float or double (f32), `B` bool (u8), `iI` repeated int64 or Shape (i32
count + u32 allocation index of an i32 array). The exporter only drops
arguments from the end for a lower API level (l.288-301). An id's argument
names are therefore the prefix of the current `functions.yaml` list whose
letters spell its code: true for 252 of 262 ids (E2). The C runtime's
`*_local_context_t` field order agrees for all 143 functions that have one,
except that `SyncBatchNormalization` drops `comm` (E2).

`data/nnabla-nnb-args.json` (built by `tests/labs/nnabla/argcodes.py`) holds
name, code, first API level and argument names, types and string choices per
id. The parser decodes each tail into `arguments` (string choices become their
names, lists are read from their allocations) and maps the tail, its list
arrays and the allocation's 0-3 bytes of zero fill. A function with no
arguments (Identity) gets no argument fields. Reported as `argument_issues`,
without stopping the parse: an id first defined above the file's API level, a
choice out of range, an allocation shorter or longer than the code, and the 10
ids without names (`Dropout_fiB`, `HardTanh_ii`/`_ff`, `HardSigmoid_ff`,
`SoftPlus_ii`, `RandomShift_iIiii`: argument lists that changed in later
releases; these are decoded with positional names `arg0`...). Codes with `F`
(repeated float: `RandomErase`, `ONNXResize`, two `FusedConvolution`) or `C`
(Communicator) are not packable by the pinned exporter (`type_to_pack_format`
returns `None`); their bytes, and any tail of an id missing from the table,
stay one opaque `argument_bytes` region.

Evidence: E2 from the sources above, plus E4 on fixtures written the way the
exporter writes (allocation order and, on little-endian, the exporter's own
`struct.pack(code)` call), in both byte orders. No converter-made NNB with
arguments was available (see Open questions).

## Test vectors and regeneration

See [lab instructions](../../tests/labs/nnabla/README.md). The oracle reads
LeNet with Google's protobuf implementation and checks the element counts
and payload hashes. It runs the pinned Sony NNB serializer with an
already-resolved Identity graph and a supplied buffer plan, without
starting the NNabla training runtime.

| Sample | Expected |
| --- | --- |
| LeNet NNP | 3 members, 19 variables, 10 functions, 8 parameters. `conv1/conv/W` has shape `[16,1,5,5]` and SHA-256 `9b637b5b25a3e651d13035ab1400e17db3c848d1cefbfab5a2c39b261bdb421c`. |
| Lab HDF5 | `conv1/conv/W` and `conv1/conv/b`, the same raw F32 bytes as binary LeNet, with indices 0 and 1. |
| Lab NNB v2/v3 F32 | 280 bytes each, 15 indices, 164-byte data area, constant at 160 with eight F32 elements, one Identity. 100% mapped including the variable padding. |
| Lab NNB v2/v3 fixed I8 | 256 bytes each, 15 indices, 140-byte data area, constant at 160 with eight signed bytes and two fractional bits, one Identity. 100% mapped including the variable padding. |
| `fixtures_nnabla.nnb_with_functions` (unit tests) | Convolution, AveragePooling, Interpolate and ClipGradByValue in both byte orders: arguments decoded, nothing opaque, two 3-byte function alignment fills. Resumes from every 7th byte. |

## Open questions

- NNB function arguments are decoded from the pinned argument codes
  (yannt-ar5), but only against fixtures that copy the exporter's packing.
  A real `nnabla_cli convert` export at several `--api` levels (e.g. LeNet
  at 1 and 45) would confirm them end to end. Names for the 10 ids that
  changed after their release would need the `functions.yaml` of that
  release.
- The tested NNB files were produced by the source serializer with a
  controlled preprocessed graph. End-to-end `nnabla_cli` conversion was
  not exercised with the current Python environment.
- The shipped protobuf descriptor is pinned to one producer snapshot.
  Unknown binary fields are kept with their wire types and spans.
  Historical field-number conflicts across producer releases have not
  been validated.
- Optimizer-only HDF5 state, noncanonical companion filenames, and
  Neural Network Console variants were not verified. Additional HDF5
  filters remain subject to the HDF5 parser's capabilities.

## Usage

Run `pparse nnabla view --print PATH` for the parse tree. With
`--breakpoint` before the command, use `obj.graphs()`,
`obj.metadata()`, or `obj.tensor("conv1/conv/W").as_numpy()`. NNB
tensors use stringified variable IDs as their names.
