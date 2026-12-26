# FORMAT: imgdnn

Status: graph (static)   Updated: 2026-12-23
(header layout from the vendor library code; no vendor sample read; bodies parsed as NNVM JSON / TVM parameters, unverified)
Blocked: no public layout; the vendor toolchain (Imagination Neural Compute SDK) is distributed through a developer portal (access terms not checked)
Producer(s): Imagination Technologies Neural Compute SDK (IMGDNN API, compiler for the PowerVR Series3NX/NNA neural network accelerator)        Extensions: `.dnn`, `params`, `.json` (Netron's registration; the `.json` and `params` entries look like they belong to a Paddle-Lite-style companion layout, unverified)        Backlog: TASK-100

Resolution: Netron **recognises** an IMGDNN file by its first six bytes, ASCII `IMGDNN`, and then refuses to
open it: "File contains undocumented IMGDNN data" (`imgdnn.js:15-17`). There is no reader behind it. This is the
whole of what is known from Netron. `ident/extensions.py` has a commented-out placeholder entry for it (l.327-338,
name "Unspecified", no links). The realistic first deliverable is identification only. Found missing by the
Netron gap list (TASK-81).

Priority note: Phase A: status=researched schema=none netron=yes(recognise only) samples=none blockers=vendor SDK, no public layout family=unknown (proprietary compiled artifact) effort=L

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| Netron `source/imgdnn.js` (46 lines) (local checkout 280e6cc7, accessed 2026-12-09) | RE (third-party reader) | magic `49 4D 47 44 4E 4E` ("IMGDNN") at offset 0, length >= 6 (`imgdnn.js:6-13`); `open()` always throws; an empty `Graph` class | MIT. Registered `['.dnn', 'params', '.json']` at `view.js:7325` (note the extension `'params'` has no dot) |
| https://developer.imaginationtech.com/solutions/neural-compute-sdk/ and https://developer.imaginationtech.com/ncsdk/ (web search results on 2026-12-09, summarised, **pages not fetched**) | official (vendor) | the Neural Compute SDK offers "compilation & runtime for neural networks" across CPU, GPU and NNA; IMGDNN is described as a neural network optimisation and runtime API | no file format information in the snippets |
| a university thesis PDF (docta.ucm.es, search result, snippet only) | folklore (secondary) | table of contents mentions "NNVM and the IMGIR format" and "IMGDNN runtime library" | IMGIR is the SDK's intermediate representation; no layout in the snippet |
| a search-result note: Imagination's IMGDNN API was integrated into Baidu's Paddle-Lite and PaddleSlim converts models for Imagination's NNA | folklore (secondary, search summary) | explains the extension list: Paddle Lite's NNA backend writes cache files whose names Netron guessed (`params`, `.json`) | not verified at the source |

Netron reader: recognise only.

## Versions
Unknown. No version field known.

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| none local; none located | | | | | | |

A public sample was not found by one web search. Paddle-Lite's `imagination_nna` backend and the Imagination NC-SDK are the two producers to look at; both need the vendor compiler for the real artifact.

## Schema and family
- Schema: none.
- Netron reader: recognition only.
- Family (§4): none established. Magic at the start suggests a custom container; parser to copy once known: probably `lazy/om` (partitioned) but that is a guess (E0).

## Identification
- Magic / signature (source-stated, E5 for the six bytes, from Netron's check): `IMGDNN` at offset 0.
- Cheap structural checks: none known beyond the magic. A fixed header with a version, section table or sizes would be found by Phase B only with a sample.
- Distinguish from: SnapML, CNTK and TensorRT files that share the `.dnn` extension: the magic discriminates (none of those start with ASCII `IMGDNN`; SnapML is protobuf, so its first byte is a tag).
- Probe design: Rank.MAGIC on the 6 bytes alone (a signature of 6 printable ASCII characters at offset 0 is a strong but not structural claim). Report as "IMGDNN (undocumented)" and expose the file as one opaque region of known length; no parse.

## File map
One opaque region covering the whole file, named `imgdnn_data`, evidence E0 beyond the magic (bytes 0..6). Per the decision-1 convention it must not be called padding or zeros.

## Structures
Unknown.

## Tensors
Unknown. A compiled NNA binary typically holds quantized weights and a command stream for the accelerator (**general expectation, not a finding**).

## Graph
Unknown.

## Provenance metadata
Unknown.

## Companion files and dependencies
Possible `params` and `.json` companions (from Netron's extension list); not verified. No container parser needed so far.

## Schemas
None.

## Inferences
| Claim | Evidence | Counter-evidence checked |
| --- | --- | --- |
| A file starting with ASCII `IMGDNN` is an Imagination NNA compiled network. | E1: Netron's matcher and error text only. | no sample; no vendor statement read |

## Findings from the vendor library (2026-12-23, static disassembly, no sample)
Source: Imagination NNA SDK as published for Paddle-Lite's demo,
`https://paddlelite-demo.bj.bcebos.com/devices/imagination/imagination_nna_sdk.tar.gz` (8,564,963 bytes,
sha256 `d5708cedefaa120f57a91ec75b2d13d6270b4622891f6289793e4ed87b99f939`, dated Oct 2020; `imgdnn.h` MIT,
IMGDNN API 1.7; libraries aarch64 only, not redistributable as far as known: kept in the scratchpad, not committed).
Disassembled `imgdnnCreateNetworkFromIR` in `libimgdnn.so` (aarch64 binutils 2.40 in a Debian 12 container).

- `IMGDNN` is **not a compiled NNA binary**. It is a 13-byte header in front of an **IR pair**: an NNVM graph
  JSON ("arch") blob and a params blob, passed together to
  `imgdnnCreateNetworkFromIR(arch_data, arch_size, params_data, params_size, err)`. This explains Netron's
  extension list (`.dnn`, `params`, `.json`).
- Header (both blobs), read by the code at 0x3ba1a0-0x3ba298 (E4 for the layout: it is the reader's own check):

  | Offset | Bytes | Check in code |
  | --- | --- | --- |
  | 0 | `IMGDNN` | `strncmp(data, "IMGDNN", 6)` |
  | 6 | `00` | both bytes `== '0'` |
  | 8 | major digit | `<= '9'`, value = byte - '0' |
  | 9 | `00` | both bytes `== '0'` |
  | 11 | minor digit | `<= '9'`, value = byte - '0' |
  | 12 | `\n` | `== 0x0a` |

  Each blob must be longer than 12 bytes. The arch and params versions must be equal ("JSON IR version and
  params IR versions mismatch"), and this library accepts only major 1, minor 7 ("Invalid IR version,
  expected ..."), so a header from this SDK is `IMGDNN001007\n`.
- After the header the arch body (size - 13) goes to NNVM's JSON loader (`NNGraphSetJSONAttr`, pass
  `LoadJSON`, then `InferShape, InferType, NNVM2IMG`). The params body is most likely TVM's NDArray list
  (the library carries `tvm::runtime::GraphRuntime::LoadParams` and `NDArray::Load`); that call site is not
  yet traced (E1).
- Compiled binaries from `imgdnnCreateNetworkBinary` are a separate `{size, data}` blob with no documented
  layout; nothing shows they start with `IMGDNN`. Paddle-Lite's NNA driver never writes one (it builds a
  network object in memory each run), so no Paddle-Lite flow produces an IMGDNN file.
- Next: trace the params loader; build a sample pair (header + NNVM JSON, header + TVM params) and, if
  aarch64 emulation is allowed, confirm it with `imgdnnCreateNetworkFromIR` as an oracle; then parse the
  body after the header with pparse's JSON and `lazy/tvm` parsers as child extractions.

## Implementation (2026-12-23, yannt-1pb; static, not checked by the vendor library)
- `lazy/imgdnn`: probe Rank.STRUCTURE on the full 13-byte header (reason names the version and the body kind),
  Rank.MAGIC when only the 6-byte magic matches; no extension rule (`.dnn`, `.json`, `params` are shared).
  States: `Header` (a cut file waits while the bytes so far can still form a header; a byte that breaks the
  pattern makes it `header: invalid` and the file one opaque region), then `Body`: a body starting with `{`
  (after whitespace) goes to `lazy/json` as child extraction `arch.json`, one starting with the TVM parameter
  magic to `lazy/tvm` as `params` (required child); anything else stays opaque (`body: unknown`).
- `view/imgdnn.py` (`Imgdnn`): `metadata()`, `version()`, `kind()`, `child()`, `document()`, `graph()` (lenient
  NNVM reader `nnvm_graph`: nodes with op names and attributes, edges from `inputs`, `arg_nodes`, `heads`,
  checked against `node_row_ptr` when present; bad references go to `errors`), `tensors()` (TVM tensors; their
  offsets are relative to the nested parameter stream, add 13 for the file offset), `regions()` (header
  `known`, body `embedded:json` / `embedded:tvm`, else `opaque`), `coverage()`, `problems()` (invalid header,
  version other than 1.7, unknown body, cut body).
- Lab: `tests/labs/imgdnn/generate.py` writes the **synthetic** pair `tests/data/imgdnn/tiny.json` (header + a
  hand-written NNVM JSON: data + p0 -> elemwise_add) and `tiny.params` (header + `tests/data/tvm/legacy.params`).
  The NNVM JSON shape (op names, `attrs` keys) is written from NNVM's schema, not from an Imagination file (E0
  for anything beyond the header).
- Tests: `tests/unit/test_imgdnn_parser.py`; batch fixtures `imgdnn` and `imgdnn-params` (load order, audit,
  XML resume); both are in `HAS_REQUIRED_CHILDREN`.
- No CLI command yet (`pparse view` through the registry works).
- Verification on aarch64 with the vendor library is the child task of yannt-1pb (no privileged emulation on
  the x86 host, user decision 2026-12-23).

## Open questions / next session
- Find any sample (Imagination developer portal downloads, Paddle-Lite demos for the Imagination NNA, forum posts) and run the first/last 4 KiB fingerprint check (§2).
- Read the Imagination Neural Compute SDK documentation (portal access may be gated: if so add a toolchain request on TASK-100 per the skill and stop).
- Read Paddle-Lite's `imagination_nna` backend source for how it names and writes the compiled model and its `params`/`.json` companions.
- Decide with the user whether an identify-only parser is worth registering before any layout is known (it would at least stop mislabelling `.dnn` files).

## Test vectors
None (no sample).
