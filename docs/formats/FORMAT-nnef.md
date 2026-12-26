# FORMAT: nnef

Resolution: "nnef" is Khronos' Neural Network Exchange Format (spec 1.0.5). It is not one file but a **model layout**: a text graph `graph.nnef`, one binary tensor file `<label>.dat` per variable (in sub-folders named by the variable label), and an optional text `graph.quant`. The layout is a plain folder, or, by the spec's recommendation, the same tree inside a tar archive with optional compression (the container is explicitly "not part of the NNEF specification", S1 5, 5.1); the Khronos model zoo ships `.nnef.tgz`. Three distinct things therefore carry the name: `graph.nnef` (text language), `*.dat` (a 128-byte-header tensor file, magic `4E EF`), and the archive. `ident/extensions.py:536-548` (`.nnef`, `.dat`, "Text-based .nnef + binary weight files") is right about the two extensions but does not mention `graph.quant` or the tar/tgz packaging; `.dat` is also listed under `tensorrt` (line 737) and `tflite` (line 765), so a bare `.dat` needs the `4E EF` check.

Status: graph   Updated: 2026-12-17
Blocked: none (tar, gzip and zip parsers already exist in pparse; the graph text needs a small hand-written tokenizer, no pparse-cont task)
Producer(s): NNEF-Tools `nnef_tools` converters (TensorFlow/Caffe/Caffe2/ONNX/TFLite to NNEF), `nnef` Python package `save_graph` (nnef 1.0.10 in `pyproject.toml`), vendor exporters        Extensions: .nnef, .dat (also `graph.quant`, `.nnef.tgz`, `.tar`, `.tgz`)        Backlog: TASK-53

Priority note: Phase A: status=identified schema=official netron=yes samples=public blockers=none family=Companion-file sets effort=M

## Sources

Access date for all web sources and the local Netron checkout: 2026-12-04. Fetched copies are under `/tmp/claude-1000/s/807194241304/scratchpad/nnef-src/` (spec text extracted from the HTML as `spec.txt`; line numbers below are of that extraction).

| Id | Source | Kind | Covers | Notes |
| --- | --- | --- | --- | --- |
| S1 | https://registry.khronos.org/NNEF/specs/1.0/nnef-1.0.5.html (v1.0.5 Revision 1, dated 2022-02-16) | official spec | text syntax (spec.txt 261-420, grammar appendix 1922-2015), tensor ops (chapter 4), container layout (1785-1790), tensor file header and item types (1791-1838), quantization file (1839-1859), quantization semantics (1860-), change log (2082-2142), `variable` op (697-713) | The registry index https://registry.khronos.org/NNEF/ lists 1.0.5 as current, previous 1.0.0 to 1.0.4, and says "NNEF version 2.0 is being developed openly" in the NNEF-Docs GitHub project (not read). Spec text is Khronos copyright with a "conditional copyright license to use and reproduce the unmodified specification" (spec.txt 96): facts only here, no text reproduced. |
| S2 | https://github.com/KhronosGroup/NNEF-Tools (default branch `main`, last push 2026-12-02 per the GitHub API), files `nnef-pyproject/nnef/binary.py`, `nnef-pyproject/nnef/__init__.py` (`load_graph`/`save_graph`), `nnef-pyproject/stdlib.nnef`, `nnef-pyproject/package_info.md`, `README.md`, `fix_nnef_binary_size.py`, `models/README.md` | official reference implementation | reference tensor reader/writer (`binary.py`), label to file mapping, stdlib fragment declarations, model zoo list, a legacy header-size bug | Apache-2.0: header of `fix_nnef_binary_size.py` and `stdlib.nnef`, `nnef_tools-pyproject/LICENSE`, classifier in `nnef-pyproject/pyproject.toml:10`; the repo root has no LICENSE file (API 404). No release tag was fetched (`releases/latest` returned nothing). |
| S3 | Netron `source/nnef.js` (84 lines), registration `source/view.js:7331` (`register('./nnef', ['.nnef', '.dat'])`); local checkout `/tmp/claude-1000/s/807194241304/scratchpad/netron`, commit dd82f5d | third-party reader (identification only) | `.nnef`: scans up to 32 lines of the first 65536 characters for `version <d>.<d>;` (nnef.js:55-67); `.dat`: first two bytes `0x4E 0xEF` and length > 2 (nnef.js:17-24); `open()` always throws "NNEF v... support not implemented" / "NNEF dat format support not implemented" (nnef.js:37-50); a graph match wins over a dat match (`filter`, 33-35) | MIT, Copyright Lutz Roeder. Netron has **no** NNEF graph or tensor reader, only the sniffing; it adds nothing about the layouts. |
| S4 | https://sfo2.digitaloceanspaces.com/nnef-public/mobilenet_v2_1.0_quant.tflite.nnef.tgz (2906520 bytes; `content-length`, `last-modified: 2021-06-02`), listed in S2 `models/README.md` | sample (public) | fingerprint check, first and last 4096 bytes only | Converted from the TF-Lite MobileNet v2 quantised model (S2 models README). Licence of the weights: not stated by the zoo (Apache-2.0 for the TF original is a guess: unconfirmed). |
| S5 | `src/thirdparty/pparse/ident/extensions.py:536-548` | project seed | exts, maintainer, links | see Resolution for corrections. |

Netron reader: sniff only (`source/nnef.js`), no parser; no Netron schema. The pparse implementation reuses: `lazy/tar`, `lazy/gzip`, `lazy/zip` (container side).

## Versions

| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| Spec 1.0 (2018-06-13) to 1.0.5 (2022-02-16) | `version 1.0;` is the only value written in the text graph (S2 `__init__.py` `save_graph` writes `version 1.0;`); Netron accepts `\d+\.\d+` (S3:59) | Change log (S1 2082-2142): 1.0 revised the tensor binary header to the fixed 128-byte aligned form; 1.0.1 deprecated `shape_of` and keyword tensor args; 1.0.3 deprecated quantization parameters inside the `.dat` and added `zero_point_linear_quantize`; 1.0.4 fixed item-type codes to mean binary not hex and added `cast`/`gather`; 1.0.5 allowed per-channel quantization arrays in `graph.quant`. The text version line stays 1.0 across these (unconfirmed whether any 1.0.x revision writes `1.0` differently: the spec's example is `version 1.0;`). | S4 |
| Tensor file version bytes | writers: `write_tensor(..., version=(1, 0))` (S2 `binary.py:113, 117`) | The reference reader rejects `major > 1 or minor > 0` (`binary.py:153`); sample bytes are `01 00` | S4 (seen) |
| Legacy header (buggy writer) | older NNEF-Tools Python code | files with **4 extra bytes** between header and data: file size == 128 + data_length + 4; `fix_nnef_binary_size.py` detects exactly that (S2 `fix_nnef_binary_size.py`, `file_size != header_size + data_length + 4`) and rewrites them (README says the bug existed in the Python read/write code). A parser must tolerate or flag size = header+length+4. | none |
| NNEF 2.0 | in public development (S1 index page) | not read | none |

## Samples

| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| mobilenet_v2_1.0_quant.tflite.nnef.tgz | not computed (head/tail Range reads only) | 2906520 | tensor file 1.0; gzip ISIZE 3788800 and CRC32 0x1a66a3ae (last 8 bytes of the file, seen) | S4 | weights licence not stated (unconfirmed) | NNEF-Tools converter run on TFLite model (S2 models/README) |

Local samples: none (`find` by name for `*.nnef`, `*.dat`, `*.nnef.tgz`, `graph.quant` under `tests/` found nothing). The fingerprint reads are in `/tmp/claude-1000/s/807194241304/scratchpad/nnef-samples/` (`head.bin` bytes 0-4095, `tail.bin` last 4096 bytes). Other public archives: ~60 `.nnef.tgz` in the zoo at `https://sfo2.digitaloceanspaces.com/nnef-public/` (S2 `models/README.md`), mostly 4-550 MB; smaller ones listed there: mobilenet_v2_1.0_quant (3.4 MB per README, 2.9 MB actual), mobilenet_v1_1.0_quant (4.3 MB). Smallest self-made sample: `pip install nnef` and `nnef.save_graph` on a hand-built graph, or `nnef_tools` converting a small ONNX model (not tried). AlexNet text example (spec.txt 2016-2068, S1 Appendix B) gives a hand-typable `graph.nnef`.

## Schema and family

- Schema: official but of the text language, not of the binary. (1) Grammar in EBNF (S1 Appendix A, spec.txt 1922-2015); (2) the operation set is declared in NNEF's own syntax in `nnef-pyproject/stdlib.nnef` (119 `fragment` lines, Apache-2.0, S2): that file is the machine-readable operation/attribute table (names, argument types, defaults), the closest thing to a shippable schema. The `.dat` header has no machine schema (prose table in S1 5.2, reference code S2 `binary.py`). Shippable: stdlib.nnef (Apache-2.0, keep notice) and a hand-written 128-byte header description from facts.
- Netron reader: sniff only (`source/nnef.js`), no layouts.
- Family (§4 catalog): "Companion-file sets" (a tree of `graph.nnef` + `*.dat` claimed by name/layout, optionally inside "Compressed/archived wrapper" tar/tgz). Parsers to copy: `lazy/tar` + `lazy/gzip` for the archive (the sample is PAX tar inside gzip), `lazy/xml` as the nearest text-structure parser for `graph.nnef` (no text-language parser exists; the grammar is small), and `lazy/safetensors` style for fixed-header single-tensor files. FORMAT docs of sibling companion-set formats: `FORMAT-ncnn.md`, `FORMAT-darknet.md`.

## Identification

- Magic / signature:
  - `*.dat`: bytes `4E EF` at offset 0, then version `major minor`; sample `4E EF 01 00` (E3: spec states it, S1 5.2; reference reader checks it, S2 `binary.py:149-154`; Netron checks the first two bytes, S3:21; seen on a real tensor in S4).
  - `graph.nnef`: no magic; the text starts (after optional `#` comments and whitespace) with `version <major>.<minor>;` (S1 3.2.4; Netron looks within the first 32 lines, S3:57-62). Not seen on bytes (the graph member was not inside the 4 KiB head): E5.
  - `graph.quant`: no magic; lines of the form `"<id>": <algorithm>(<named args>);` (S1 5.3). Not seen.
  - Archive: gzip `1F 8B 08` (sample flags byte 0x08 = FNAME present, the original file name `mobilenet_v2_quant.tflite.nnef.tgz` follows at offset 10) wrapping a tar; the first tar member of the sample is a PAX extended header `././@PaxHeader` (typeflag `x`) holding `uid`, `gid`, `mtime` records, then `variable34.dat` (all seen).
- Cheap structural checks:
  - `.dat`: u32 at 4 (`data_length`) + 128 == file size (or == tar member size); rank at 8 <= 8; extents beyond `rank` zero; product(extents) * bits / 8 (rounded up for 1-bit) == data_length; bytes 52-127 all zero (reserved plus deprecated parameters). All hold on the sample tensor (see Inferences). Deprecated item types 2/3 may carry non-zero parameters in bytes 52-83 (S1 5.2), and the legacy bug adds 4 bytes at the end.
  - Layout: every `variable(... label = 'a/b')` in `graph.nnef` must have a member `a/b.dat` (S2 `load_graph`; leading `/` stripped); shape in the `.dat` must equal the shape in the graph (S1 5.2 last sentence, S2 `load_graph`).
- Distinguish from: `.dat` is generic (`.dat` under tensorrt/tflite in `ident/extensions.py:737, 765`), so only `4E EF` identifies it; `.nnef` text could be confused with any text starting with `#` comments, so require the `version N.N;` line followed by `graph` (grammar: version, extensions, fragments, then a mandatory `graph` definition, S1 3.2.4). tar/tgz: confirm a `graph.nnef` member (or any `*.nnef`) before claiming.
- Probe design: Rank.MAGIC for `.dat` (`4E EF` + consistent header arithmetic upgrades to STRUCTURE); Rank.STRUCTURE for a text `.nnef` that matches `version N.N;` and contains `graph <id>(`; archives are claimed by the tar/gzip probes and then the scanner `Claim` looks for `graph.nnef`; weak signals: bytes 52-127 zero, rank <= 8 and zero extents after rank.

## File map

`.dat` (from S1 5.2 and the reference code S2 `binary.py:113-142`, offsets cumulative; evidence E3 for the whole header on one real tensor, see Inferences):

| Offset | Length | Name | Type/Encoding | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| 0 | 2 | magic | bytes `4E EF` | E3 (spec + sample) | no |
| 2 | 2 | version | u8 major, u8 minor (sample 1, 0) | E3 | no |
| 4 | 4 | data_length | u32 LE, bytes of data starting at 128 | E3 (sample: 55296 = 96*576*1*1 bytes, file 128 + 55296) | no |
| 8 | 4 | rank | u32 LE, <= 8 | E3 (4) | no |
| 12 | 32 | extents | 8 x u32 LE; zero after `rank` | E3 (96,576,1,1,0,0,0,0) | no |
| 44 | 4 | bits per item | u32 LE, <= 64 | E3 (8) | no |
| 48 | 4 | item-type code | u32 LE, see Tensors | E3 (value 1 as u32 at 48) | no |
| 52 | 32 | item-type parameters | deprecated, zero for plain types | E1 (zero in sample) | no |
| 84 | 44 | reserved | zeros | E1 (zero in sample) | no |
| 128 | data_length | data | row-major packed bitstream | E3 (length equals product of extents) | no |

`graph.nnef`, `graph.quant`: text files, no offsets. Archive: tar members in any order (graph member position unknown: in the sample `variable34.dat` is the first real member, so `graph.nnef` is elsewhere, probably last: unconfirmed).

## Structures

- Tensor header: above. Extent: the file ends at `128 + data_length` (S1 5.2, S2 `binary.py:161`). Multi-byte fields are little-endian; the reference code byte-swaps on big-endian hosts (`binary.py:90-110`). Item data of the 8-bit types needs no swap.
- Graph text, per grammar (S1 3.2): `version X.Y;`, zero or more `extension IDENT+;` (names `KHR_enable_fragment_definitions`, `KHR_enable_operator_expressions`, `EXT_...`, `VENDOR_...`: S1 3.2.2-3.2.4), zero or more `fragment` definitions, then exactly one `graph name( inputs ) -> ( outputs ) { assignments }`. Each assignment is `lvalue = op<dtype>?(args);`. Literals: numbers, quoted strings, `true`/`false`, arrays `[..]`, tuples `(..)`; comments start with `#` (S1 3.1). Flat documents (no fragments, no extensions) are the simple case; compound documents use fragments.
- Quantization file: one line per tensor, `"id": algorithm(named=literal, ...);` where id is an activation tensor name (S1 5.3) and arrays may nest for per-channel ranges (S1 5.3, 1.0.5 change).
- Labels: allowed characters `a-zA-Z0-9_-./\`, matched case-insensitively for sharing (S1 4.1.3); files are `<label>.dat`; extra versions of the same data may follow the name with further extensions after `.dat` (S1 5.1).

## Tensors

- Metadata: the `.dat` header carries rank, extents, bits and item type but **no name**. The name/label comes from the graph (`variable(shape = [...], label = '...')`) and the member path; the tensor shape is duplicated in the graph (checkable redundancy, E3 when equal).
- Data: in the companion `.dat` (one tensor per file), starting at 128; row-major, packed bitstream; for 1-bit items the last byte is zero padded (S1 5.2, S2 `binary.py:129, 178`).
- Item types (u32 at offset 48; S1 5.2, S2 `binary.py:21-27` ItemType): 0 float (bits 16, 32, 64), 1 unsigned int, 2 quantised unsigned, 3 quantised signed, 4 signed int, 5 bool (S1: 1 or 8 bits; the reference reader only decodes `bits == 1` as bool, `binary.py:72, 177`, so 8-bit bool is spec-allowed but unconfirmed in practice). Reference code pairs: float 16/32/64, int and uint 8/16/32/64, qint/quint 8/16/32/64, bool 1 (`binary.py:51-73`). Deprecated: for code 1 a non-zero first parameter word means signed (S1 5.2, `binary.py:172-173`).
- Vendor code: the spec says the code is "split into two 2-byte parts, the first a vendor code, the second the item type, vendor 0 = Khronos" (S1 5.2). In the sample the item type 1 is stored as `01 00 00 00` at offset 48, so the item type is the low 16 bits and the vendor code the high 16 bits of the LE u32 (reading the spec's "first" as most significant). Open question: no vendor-coded sample seen.
- Quantisation: the `.dat` stores integer indices only; the real-value mapping lives in `graph.quant` (preferred) or in deprecated per-file parameters (S1 5.2, 7.1). Decoding formulas: linear min/max (`q/r*(max-min)+min`, r = 2^b - 1) and logarithmic (S1 5.2); the newer `zero_point_linear_quantize` takes zero_point and scale tensors (S1 4.9.5, 1.0.3/1.0.5 log). The graph can also contain quantise ops inline (S1 7.1). Sample: MobileNet v2 quant has `variable34.dat` stored as item type 1 (plain unsigned 8-bit, shape [96, 576, 1, 1]); where its scale/zero-point sit (graph or `graph.quant`) was not visible in the bytes read.
- dtype registry mapping (decision-2): F16, F32, F64, U8/U16/U32/U64, I8/I16/I32/I64, BOOL (bit-packed), plus quantised ints (QU*/QI*) = stored ints with parameters held outside the tensor file. No bf16, no fp8, no sub-byte ints other than 1-bit bool (bits field allows 1..64 for ints per "maximum bits per item is 64", unconfirmed that odd widths such as 4 occur).
- Packed byte length: `ceil(count * bits / 8)` (S1: bit-stream packed continuously; the reference code uses `count*bits/8` for byte-multiple widths and `(count+7)//8` for bits 1, `binary.py:129`). Whether non-multiple-of-8 widths (e.g. 4 bits) pack continuously per the spec text: spec says yes, unconfirmed on bytes.

## Graph

- Node record: an operation invocation `outputs = name(inputs, attrs)`; the op vocabulary is the NNEF standard operations (S1 chapter 4, 119 declarations in S2 `stdlib.nnef`: tensor introducers `external`, `variable`, `constant`, `update`; element-wise, sliding-window (conv, pools), reduce, shape, RoI, normalisation, quantisation fragments) plus custom fragments defined in the document (needs the fragment extension) or vendor operations. No numeric op ids.
- Edges: by identifier (names of tensors assigned on the left-hand side; each name assigned once, S1 3.3.4). Arrays and tuples of tensors are first-class values.
- Graph inputs/outputs: listed explicitly in the `graph name(inputs) -> (outputs)` header; inputs are tensors introduced by `external(shape = ...)` (S1 3.2.1, 4.1.1). Constants via `constant(shape, value)` inline (S1 4.1.2); weights via `variable` + `.dat`.
- Subgraphs / control flow: none at graph level. One graph per document; compound `fragment` definitions are compile-time macros. `for ... in ... if` exists only as compile-time array comprehension and in fragment definitions (S1 3.2.3, "Compile-time Looping" at spec.txt 641); recurrence is expressed by `variable` plus `update` ops across invocations (S1 2.2, spec.txt 190, 4.8). Shape inference is defined only without custom operations (S1 6).

## Provenance metadata

No producer/version strings in the format. The `.dat` has none; the graph carries only the `version X.Y;` and extension names. Archive-level metadata only (gzip FNAME and mtime, tar PAX uid/gid/mtime of the packager; seen on S4: PAX records `uid`, `gid`, `mtime=1622631198.43`, a 2021-06-02 timestamp consistent with the HTTP `last-modified`).

## Companion files and dependencies

- Layout (S1 5.1): `graph.nnef` (required, must have that name), `<label>.dat` for each variable (folders from `/` in label), optional `graph.quant`, optional vendor files/sub-folders (ignored by others). Referenced by name only; no pointers in the files. NNEF-Tools `load_graph(path)` opens a folder and reads `graph.nnef`, optional `graph.quant`, then `<label>.dat` per `variable` op (S2); given a file path it parses the graph only, without weights. A folder, a `tar`, `tar.gz`/`.tgz` and (the spec says "optional compression and encryption") other compressors are all valid carriers.
- Netron (S3) accepts any `*.nnef` filename, whereas the spec requires `graph.nnef`; follow the spec for claiming archives and be lenient for loose files.
- Containers: tar (done, `lazy/tar`), gzip (done), zip (done), bzip2/xz/7z (exist). No missing container: no `pparse-cont` task is needed for NNEF. Whether `lazy/tar` handles the PAX extended headers seen in S4 (first member `././@PaxHeader`) was not checked (out of scope): first thing to test in Phase B.
- Encryption: the spec says the container "may also provide compression and encryption mechanisms" (S1 5); none observed.

## Schemas

None shipped yet. Candidate data files: the NNEF operation declarations from `stdlib.nnef` (Apache-2.0, S2; parsed by the same text tokenizer as `graph.nnef`, since it is NNEF syntax) and a small JSON/YAML table of the 128-byte `.dat` header and item-type codes (authored from S1/S2 facts, not copied).

## Inferences

| Claim | Evidence | Counter-evidence checked |
| --- | --- | --- |
| `.nnef.tgz` is a gzip stream (flags 0x08 FNAME, name `mobilenet_v2_quant.tflite.nnef.tgz`) whose content is a PAX tar with flat members `variableNN.dat` | E3: gzip magic `1F 8B 08 08` at 0; inflating the first 4 KiB gives a `ustar` header at offset 0 with name `././@PaxHeader`, typeflag `x`, 64-byte payload; the next header (offset 1024) is `variable34.dat`, size 55424 | member naming `variable34` shows the converter's labels are flat (no `/` folder), not a contradiction of S1 5.1 |
| `.dat` header layout (magic 4E EF, version 1.0, data_length at 4, rank at 8, extents at 12, bits at 44, item type at 48) | E3/E4: decoded `variable34.dat` header: `4e ef 01 00`, data_length 55296, rank 4, extents (96, 576, 1, 1, 0,0,0,0), bits 8, item type 1, bytes 52-127 zero; 96*576 = 55296 = data_length; tar member size 55424 = 128 + 55296 | only one tensor checked; the data bytes themselves (first 32 bytes: `a0 a8 8d a1 7d a9 96 8c ...`) look like uint8 weights (E1) |
| gzip trailer of the sample: CRC32 0x1a66a3ae, ISIZE 3788800 (last 8 bytes, little-endian) | E1: ISIZE is a multiple of 10240 (370 x 10240), the default tar blocking-factor-20 record size, consistent with a tar stream | CRC not verified (whole stream not read); ISIZE is mod 2^32 and the file is well below that |
| `graph.nnef` begins with `version 1.0;` in this sample | not checked (member not in the head); E5 only from the spec and `save_graph` | the member is beyond the 4 KiB read |

## Open questions / next session

- Obtain samples covering vendor item types, uncommon packed widths, and historical 132-byte headers.
- Parse compound fragment definitions and extended expressions from official grammar and test samples.
- Compare the NNEF 2.0 text grammar and binary tensor layout.
- Verify alternate tensor filenames such as `.dat.<ext>` and additional archival carriers.

## Test vectors

Sample S4 (only head/tail read): gzip magic at 0; tar entry at 0 `././@PaxHeader` (typeflag `x`); entry at 1024 `variable34.dat` size 55424 (decoded from the octal size field); tensor header at tar offset 1536: `4e ef 01 00`, `00 d8 00 00` (data_length 55296), rank 4, extents 96/576/1/1, bits 8, item type 1; expected `.dat` size 128 + 55296 = 55424. Counts and coverage for the full archive are recorded below.

## Full-sample verification (2026-12-17)

The public MobileNet archive SHA-256 is
`5bf22939c5af575320fb88c876c7907d566cdedb9b9184db91ddc449d2c8f7b9`.
Tar extraction yielded the 14970-byte v1.0 graph (174 assignments), 22962-byte
`graph.quant` (174 entries), and 106 tensor files. Every variable label
resolved and all 106 shapes matched (E3). Fifty-three tensors use item type 1
at 8 bits and 53 use item type 4 at 32 bits (3,543,268 payload bytes total).
Quantization is external, using `zero_point_linear_quantize` parameters.
The graph input is `external1` and output is `reshape1`.

## Implemented support

Flat graph calls, graph I/O and quantization entries parse incrementally.
The view accepts a loose graph, a model directory or a tar/gzip model archive.
The scanner groups graph siblings and the view can find nested variable labels
in the enclosing tar. Tensor data stays deferred at its extraction-relative
offset. The legacy 132-byte header variant is exercised by a synthetic fixture.
The PAX MobileNet archive parses all 174 graph calls, 174 quantization entries
and 106 tensor files. The graph, quantization and DAT members are fully mapped,
and all 106 raw payload hashes were independently verified against tar members.
Compound fragment and extension expressions can leave named opaque spans.

Follow-up `yannt-7e7` tracks compound grammar, NNEF 2.0 and additional tensor variants.
