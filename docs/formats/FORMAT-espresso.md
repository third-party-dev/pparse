# FORMAT: espresso

Status: graph   Updated: 2026-12-22
(identified = fingerprint check on one public sample, see "Inferences"; no Phase B walk)
Blocked: none for the JSON `.net` variant; the binary `pbze` `.net` variant needs an LZFSE codec (not in the stdlib)
Producer(s): Apple's Core ML compiler (`coremlc` / `xcrun coremlcompiler`, Xcode) writing the `neuralnetwork` flavour of `.mlmodelc`; Apple system frameworks ship pre-built ones (e.g. under `/System/Library/...`)        Extensions: .espresso.net, .espresso.shape, .espresso.weights        Backlog: TASK-34

Resolution: "Espresso" here is the on-disk intermediate representation of
Apple's Espresso inference engine, as found inside a compiled Core ML model
directory (`<name>.mlmodelc/model.espresso.{net,shape,weights}`). It is a
**set of three companion files**, not one file: a JSON network description
(`.net`), a JSON per-layer output-shape table (`.shape`), and a binary blob
store (`.weights`). The `.net` refers to the weights file by name (`storage`
key) and by blob number. `ident/extensions.py:235-238` lists the three
extensions, with maintainer/purpose/links still "Undefined/Unknown/empty";
it carries no byte-level claim, so nothing there is contradicted. It does
not mention that the `.net` can also be a binary `pbze` wrapper (see below).
This is a different artifact from the `.mlmodel` protobuf (`coreml` entry) and
from the newer ML Program (`model.mil` + `weights/weight.bin`); Netron
refuses the latter two inside an `.mlmodelc` (`source/coreml.js:194-199`).
Not a duplicate of another task (the `coreml` entry is separate).

Priority note: Phase A: status=identified schema=none netron=yes samples=public blockers=none family=Companion-file sets effort=M (JSON + a trivial blob table; pbze variant needs LZFSE)

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| Netron `source/espresso.js` (461 lines), `source/espresso-metadata.json`; registered at `source/view.js:7333` for the three extensions and the `.mlmodelc` folder suffix; local checkout dd82f5d, accessed 2026-12-04 | RE (third-party reader, validated on real files by its author; not by us beyond the fingerprint check) | detection predicates (l.6-25), companion lookup by name (l.251-282), weights blob table reader (l.283-295), `.shape` reader (l.266-272), per-layer blob handling and dtype choice (l.315-379), version string (l.297-301) | MIT (Lutz Roeder, `LICENSE`). Metadata file lists only 21 layer type names with categories (convolution, inner_product, activation, softmax, transpose, pool, instancenorm_1d, batch_norm, batchnorm, reshape, dynamic_quantize, dynamic_dequantize, concat, general_concat, upsample, relu, prelu, tanh, squeeze, rnn_arch, flatten) |
| Netron `source/darknet.js:9` | RE | shows `.espresso.weights` must be excluded from the generic `.weights` (darknet) claim: identification by name suffix only | confusable-format note |
| https://machinethink.net/blog/peek-inside-coreml/ (accessed 2026-12-04; posted 2017-08-21) | RE / blog | file roles in a `.mlmodelc`: `.net` is "a regular text file ... in a JSON format", has `"storage"` and `"format_version" : 200`; `.shape` holds output sizes of layers; `.weights` is the learned parameters (96 MB for Inception-v3) | no byte layout; no license stated ("educational / entertainment purposes") |
| https://fritz.ai/reverse-engineering-core-ml/ (accessed 2026-12-04; page last updated 2024-04-17) | RE / blog | `.weights` = section count, per-section size table, section data; `blob_weights`/`blob_biases` in `.net` are section numbers; `.shape` purpose "not immediately clear" | derived from the gist below; no license stated |
| https://gist.github.com/kiddyboots216/ee350b3e6937383481b05fcdf3bc4225 (accessed 2026-12-04; created 2019-11-12) | RE (code) | `parse_weights.py`: `<i` count + 4 pad bytes, then per section `<iiii` = (blob number, pad, byte count, pad), then data, read as float32 | no license shown. Agrees with Netron's u64 view (a u64 whose upper half is zero) |
| https://raw.githubusercontent.com/mdaiter/ane/main/pbze.py and `espresso.py` (accessed 2026-12-04) | RE (docstrings + code; `pbze.py` header "inferred") | binary `pbze` wrapper of `.net`: magic `pbze` @0, LZFSE (`bvx2`) payload @28, uncompressed size big-endian u32 @16; JSON keys seen in system models (`metadata_in_weights`, `analyses`, `properties`, `shape`, `subnetworks`, `format_version` 200 or 300); list of layer types seen (inner_product, convolution, batch_matmul, elementwise, activation, softmax, reduce, reshape, transpose, concat, general_concat, split_nd, general_slice, expand_dims, load_constant, dynamic_quantize, dynamic_dequantize, instancenorm_1d, get_shape, nonzero, scatter_nd, tile) | README license text only ("research and interoperability"), no SPDX license file seen. Facts only; not verified by us |
| https://pkg.go.dev/github.com/tmc/apple/x/espresso (v0.6.19, accessed 2026-12-04) | RE (a writer: `Builder.Build()` / `BuildWithWeights()` emit net JSON, shape JSON and weights binary; `ReadEspressoShape` parses the shape file; default `format_version` 200) | gives an independent producer, handy to make test files | MIT. The page does not describe the weights byte layout; source files not read |
| https://arxiv.org/html/2611.31688 (accessed 2026-12-04, via fetch summary only) | folklore / secondary (security paper) | Table 2 calls `.espresso.weights` "small uint32 index header, then weight values"; one 208-byte `model.espresso.weights` with four dense weights at offset 0xc0 | claims unconfirmed; the 0xc0 offset does not fit the u64-count + 16-byte-entry table unless alignment or other padding exists (see Open questions) |
| `ident/extensions.py:235-247` | in-repo seed | extensions, name "Espresso (ML/format)" | "TODO: Try harder"; no facts |
| Apple documentation / header files | official | none found; Espresso.framework is private API and no public spec was located | do not read vendor-confidential material |

Netron reader: yes (`source/espresso.js`, `source/espresso-metadata.json`; no bundled schema).

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| `format_version` 200 (Netron prints it as "v2.0": major = value/100, minor = value%100, `espresso.js:297-301`) | 2017-era Core ML compiler (SqueezeNet sample, E3 in Inferences) | baseline | SqueezeNet sample below |
| `format_version` 300 | newer system models (mdaiter/ane `espresso.py` docstring: "200-300") | unknown (unconfirmed); more layer kinds (`batch_matmul`, `split_nd`, `load_constant`, ...) and keys (`metadata_in_weights`, `subnetworks`) mentioned | none |
| binary `pbze` `.net` wrapper | system imaging models (mdaiter/ane) | JSON is LZFSE-compressed; unrelated to `format_version` | none |

Netron's code also handles control-flow layer types `loop` (`conditionNetwork`, `bodyNetwork`) and `branch` (`ifBranch`, `elseBranch`), `espresso.js:104-116`, suggesting nested sub-networks exist in newer files (unconfirmed; `subnetworks` key per mdaiter).

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| `SqueezeNet.mlmodelc/model.espresso.net` | not computed (only first/last 4 KiB read) | 18,962 B | 200 | https://github.com/praeclarum/Demo11/tree/master/Demo11/Resources/SqueezeNet.mlmodelc (raw.githubusercontent.com, accessed 2026-12-04) | repository has no LICENSE file (404 at root); SqueezeNet weights are an Apple Core ML sample; do not commit | Xcode Core ML compile of a SqueezeNet `.mlmodel` (circa 2017; exact tool/version unknown) |
| same dir `model.espresso.shape` | not computed | 3,802 B (read whole) | n/a | same | same | same |
| same dir `model.espresso.weights` | not computed | 4,991,040 B (only first 4 KiB + last 32 B read) | n/a | same | same | same |
Local samples: none (`find` of `*.espresso.*`, `*.mlmodelc`, `*.mlmodel`, `*.mlpackage` under PKG/tests found nothing). The sample was only read through range requests into the scratchpad directory `/tmp/claude-1000/s/807194241304/scratchpad/esp/` (head 4 KiB of net/weights, tail of net, whole shape); nothing uploaded.
Other sources of small samples: `xcrun coremlcompiler compile in.mlmodel outdir` on macOS (unconfirmed command), the `tmc/apple/x/espresso` Go builder (MIT), and system models under `/System/Library/...` on macOS (Apple-licensed, not redistributable).

## Schema and family
- Schema: none (no official `.proto`/JSON schema; net layers are loose JSON dicts whose keys vary per `type`). A hand-written JSON-key table (per layer type) is the realistic "schema"; shippable if written from observed keys.
- Netron reader: yes (`source/espresso.js`).
- Family (§4 catalog): **Companion-file sets** (claim by name; `.net` JSON + `.weights` binary + `.shape` JSON, found together in an `.mlmodelc` directory). Parser to copy: `lazy/json` for the two JSON files; the scanner `Claim` mechanism (`lib/identify.py`, per SKILL §4) for the set; for the weights table the closest layout is `lazy/safetensors` (count + table + data), but there is no JSON header.
- Close relatives (not the same format): `coreml` entry (`.mlmodel` protobuf, `ident/extensions.py:148`), ML Program `.mlpackage`/`.mlmodelc` with `model.mil` + `weight.bin` (Netron reports unsupported, `coreml.js:194-199`).

## Identification
- Magic / signature: none for `.weights` and for JSON `.net`/`.shape`. The `.net` may instead start with `pbze` @0 (mdaiter/ane `pbze.py`, unconfirmed by us).
- Cheap structural checks (<=4 KiB head, optional tail):
  - `.net` (JSON): an object with array `layers` and a truthy `format_version` (Netron `espresso.js:8-12`); in the sample also `storage` (string naming the weights file) and `properties`. Last 4 KiB of the sample ends with the closing `]` / `}` of the layers array.
  - `.shape` (JSON): an object with `layer_shapes` (`espresso.js:14-18`); each entry `{n,k,w,h}` (`espresso.js:268`).
  - `.weights`: first u64 LE = N blobs; then N entries of (key u64, size u64); data follows contiguously. Arithmetic that must hold: `8 + 16*N + sum(size) == file size` (confirmed on the sample, E4). Keys were `0..N-1` in order in the sample.
  - `.net` pbze: `pbze` @0, `bvx2` @28 (unconfirmed).
- Distinguish from: darknet `.weights` (excluded by name suffix in Netron, `darknet.js:9`); `.mlmodel` protobuf; MIL `weight.bin` (magic 0xdeadbeef within the first 256 bytes, `coreml.js:62-67`); generic `.json`.
- Probe design: Rank.EXTENSION on the double suffix (`.espresso.net|shape|weights`) for the weights file (no content signal other than the tiling arithmetic, which can be used as a strong STRUCTURE check if the whole table fits); Rank.STRUCTURE for `.net`/`.shape` (JSON keys). Weak signals: `.mlmodelc` parent directory, sibling files present, `storage` naming a sibling.

## File map
Only what is stated by sources or confirmed in the fingerprint check.
| Offset | Length | Name | Type/Encoding | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| `.weights` 0 | 8 | blob_count N | u64 LE | E4 (tiling) | no (Phase B) |
| 8 | 16*N | blob table: (key u64, size u64) x N | LE | E4 | no |
| 8+16*N | sum(size) | blob data, concatenated in table order, no alignment seen | raw (float32 in the cases Netron handles; some blobs int8/f16) | E4 for extent, E1 for contents | no |
`.net` and `.shape` are plain JSON texts (one object each); the file map for them is the JSON parse tree.

## Structures
Per sources (Netron `espresso.js`), unconfirmed except where stated:
- `.net` top level: `storage` (weights file name; Netron falls back to `<stem>.espresso.weights`, l.275), `format_version`, `layers[]`, `properties` (empty object in sample). Newer: `analyses`, `metadata_in_weights`, `shape`, `subnetworks` (mdaiter, unconfirmed).
- Layer object: `type`, `name`, `top` and `bottom` (comma-separated tensor-name strings; multiple names allowed, `espresso.js:306-307`), type-specific parameters, and numeric blob ids named `blob_*` (Netron throws on unknown `blob_*` keys, l.358-361). Optional: `weights` (a dict of named blob ids: `wBeta`, `wGamma`, `W_S8`, `W_int8`, `W_t_int8`, l.417-431), `has_biases`, `fused_relu`/`has_relu`, `fused_tanh`/`has_tanh`, `has_prelu`, `has_batch_norm`.
- Blob keys Netron knows: `blob_weights` (float32), `blob_weights_f16` (float16), `blob_biases`, `blob_batchnorm_params` (float32 [4, C]); suffix `_S8` / `_int8` in a `weights` entry means int8.
- Shape table: `layer_shapes{name: {n,k,w,h}}`; Netron orders dimensions `[n,k,w,h]` and types every named value float32 (l.268, 400).
- Weights table: see File map.

## Tensors
- Metadata: there is no per-blob dtype/shape in `.weights`. dtype and shape are implied by the owning layer's parameters in `.net` (convolution: `[C, K, Nx, Ny]` per Netron l.318; inner_product: `[nC, nB]`; biases `[C]`; batchnorm `[4, C]`), so tensor extraction is layer-driven.
- Data: in `.weights`, blob `key` -> (offset = `8 + 16*N + sum(size of blobs before it in table order)`, length = `size`); offsets are derived, there is no stored offset (Netron l.286-294; E4 for the extent arithmetic on the sample).
- dtype registry names (decision-2): F32 (default), F16 (`blob_weights_f16`), I8 (`*_S8`, `*_int8`), plus quantised inner_product (`quantization_mode`, `is_lookup`, mdaiter, unconfirmed). Quantisation parameters (scale/zero-point/lookup tables) are not located by sources.
- Observation (E3, three layers of the sample): weights blobs match `C*K*Nx*Ny*4` bytes exactly (e.g. conv1: 64*3*3*3*4 = 6912), but the bias blob is 4x `C*4` (conv1 C=64: blob 1 is 1024 B, expected 256 B; fire2 squeeze C=16: blob 5 is 256 B; expand C=64: blob 9 is 1024 B). Netron types biases as `[C]`, which would not cover the whole blob. Cause unknown (see Open questions).
- Sample blob table pattern: blob 0 has 56 B, and every even key >0 seen so far (2, 4, 6, 8, 10, 100, 102) has size 0 (E1; the odd keys 1, 3, 5, 7, 9, 11, 101, 103 carry the data).

## Graph
- Node record: `type` string (op name; Netron strips an optional `prefix:` with `split(':').pop()`, l.153), attributes = remaining keys. Ops seen in the sample: convolution, pool, concat, softmax. Larger set in Sources (mdaiter, Netron metadata).
- Edges by tensor name: `bottom` -> inputs, `top` -> outputs; both may list several comma-separated names. Graph inputs/outputs are not given explicitly in Netron's reader (it creates `inputs`/`outputs` empty); they must be inferred from names that are never produced / never consumed (open question).
- Fused activations are flags on the layer (`fused_relu`, `has_relu`, `fused_tanh`, ...), Netron renders them as a `chain`.
- Subgraphs / control flow (decision-3): `loop` and `branch` layer types with nested networks (Netron l.104-116, unconfirmed on a sample); `subnetworks` key (mdaiter). Graph shape is a flat, topologically ordered list of layers in the sample.

## Provenance metadata
Not covered in breadth pass. `properties` (empty in the sample) is the likely place; `metadata_in_weights: bool` (mdaiter) suggests metadata can sit in the weights file (unconfirmed). The sibling `.mlmodelc` files (`coremldata.bin`, `metadata.json`, `model.espresso.*`; Netron matches `metadata.json` fields `metadataOutputVersion`/`specificationVersion` at `coreml.js:59-61`) carry Core ML specification versions.

## Companion files and dependencies
- `.net` -> `.weights` by `storage` string; `.shape` by sibling name (`<stem>.espresso.shape`); all three live in one directory, usually `<name>.mlmodelc/` (Netron `espresso.js:251-282`).
- Neighbouring files in an `.mlmodelc` (`coremldata.bin`, `metadata.json`, `analytics/`, `model/` for ML Program) are other formats, out of scope here.
- Containers lacking a pparse parser: none (JSON parser exists at `lazy/json`; `.mlmodelc` is a plain directory). Codec needed only for pbze `.net`: LZFSE (not in the stdlib; goes behind `lib/codecs.py`, SKILL §1.5). No `pparse-cont:` task created.

## Schemas
None shipped. A per-layer-type key table could be derived from observed models and kept as a data file under `data/`.

## Inferences
| Claim | Evidence | Counter-evidence checked |
| --- | --- | --- |
| `.weights` = u64 N, N x (u64 key, u64 size), then data; `8 + 16*N + sum(size) == file size` | E4: sample `SqueezeNet.mlmodelc/model.espresso.weights`, N=104, header ends at 1672, sum(size)=4,989,368, total 4,991,040 = Content-Length; keys 0..103 in order. Matches Netron l.285-294 and the `<iiii>` gist (two independent readers agree) | arXiv summary (uint32 header, 0xc0 offset) not reproduced; not a contradiction for this sample |
| `.net` JSON keys `storage`, `format_version`=200, `layers[]`, `properties` | E3: head 4 KiB and tail 4 KiB read; satisfies Netron's predicate `espresso.js:10`; tail ends layers/object cleanly | none |
| blob ids in `.net` index the `.weights` table | E3: conv1 `blob_weights`=3 and 6912 B = 64*3*3*3*4; fire2 `blob_weights`=7 and 4096 B = 16*64*1*1*4 | bias blobs 4x larger than `C*4` (unexplained, listed above) |
| `.shape` has `layer_shapes{name:{n,k,w,h}}` | E3: read whole (3,802 B), 40 entries, JSON parses | none |
| pbze wrapper, LZFSE, `bvx2` @28 | not checked (no sample) | - |
The fingerprint check read only: first 4 KiB of `.net` and `.weights`, last 4 KiB of `.net`, last 32 B and the table of `.weights` (table is inside the first 4 KiB), the whole `.shape`.

## Open questions / next session
- Bias blob size 4x `C*4`: padding per channel (16 B per channel?), a different layout (4 float per channel), or does Netron mis-shape it. Check bytes of blob 1 against `blob_biases` of conv1.
- Even keys with size 0 and blob 0 of 56 B: what are they (placeholder slots, per-layer metadata)? Check whether any `.net` key references them.
- Whether blobs are aligned in other files: the arXiv summary reports data at 0xc0 in a 208-byte file, which does not equal `8+16*N` for any integer N (192 = 8 + 16*11.5); either padding/alignment or a different header in newer files.
- `pbze` header: probably that of `pbzx` with another compressor: the magic, u64 size of a block, then for each block u64 raw size and u64 compressed size, all big-endian, which makes 28 bytes and fits the two places that mdaiter/ane found (inferred 2026-12-27; no file by Apple's tools checked). The fourth letter names the compressor: a public reader of `pbzx` maps `e` to LZFSE. Open: whether the 4-byte magic is the only wrapper variant; need a system model (not public) or the Apple-licensed samples; plan an LZFSE decoder via codec layer.
- Layer parameter vocabularies per `type` for `format_version` 200 vs 300; quantised inner_product storage (`quantization_mode`, lookup tables, scales).
- Graph input/output naming (no explicit lists in Netron's reader); `loop`/`branch`/`subnetworks` structure.
- Version history of `format_version` (200 -> 300) and which Xcode/OS versions emit them.
- Whether `.net` files can contain duplicate/non-UTF-8 bytes or very large JSON (hostile-input limits).

## Test vectors
Sample `SqueezeNet.mlmodelc` (public, not stored in PKG): weights N=104 blobs, header 1672 B, data 4,989,368 B, total 4,991,040 B; `.net` 18,962 B, `format_version` 200, first layer `conv1` convolution with `blob_weights`=3 (6912 B) and `blob_biases`=1 (1024 B); layer types seen: convolution, pool, concat, softmax; `.shape` 3,802 B with 40 `layer_shapes` entries. Expected coverage: tensors from layer-driven blob lookup; op count not yet measured (only head/tail of `.net` read).

## Implementation (2026-12-22)

Code: `lazy/espresso`, `view/espresso.py`; CLI `pparse espresso view <model.espresso.net>` (companions found beside it).
No producer exists off macOS, so unit tests use a synthetic triple (`tests/unit/fixtures_espresso.py`). The public
SqueezeNet sample was checked locally (not committed, no license): run with `ESPRESSO_SAMPLE_DIR=<dir>`.

Confirmed on that sample:
- E4: the blob table tiles `.weights` exactly; all 52 weight/bias references resolve.
- E3: **bias blobs are `C` float32 followed by `3*C` zero floats** (all 26 convolutions). The view reports
  `shape=[C]`, `nbytes=4*C`, `padding_bytes=12*C`. This answers the "4x" open question.
- Convolution weights are `C*(K/n_groups)*Nx*Ny` floats (groups > 1 not present in the sample: unconfirmed).

Darknet's `.weights` probe now declines `*.espresso.weights`.
Not done: LZFSE (`pbze`) nets stay opaque; `loop`/`branch` sub-networks are not expanded (kept as layer attributes);
int8 quantization parameters.
