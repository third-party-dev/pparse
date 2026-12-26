# FORMAT: darknet

Status: complete (layout; see "pparse parser")   Updated: 2026-12-22
(header, cfg grammar, per-layer payload order, conv/connected axis order and channel propagation confirmed on bytes and
against the reference implementation; graph edges are source-stated only)
Blocked: none (the `.weights` layout needs the companion `.cfg`; both ship together)
Producer(s): pjreddie/darknet (header 0.1.0 / 0.2.0), AlexeyAB/darknet (0.2.5), hank-ai/darknet (not sampled)        Extensions: .cfg, .weights (ident also lists .model, .txt)        Beads: yannt-lij

"darknet" is the Darknet framework's native model pair: a `.cfg` text file (INI-like, one `[section]` per layer) and
a `.weights` binary (3 x int32 version, a `seen` counter, then raw float32 values in cfg layer order with no names,
shapes or offsets). The `.weights` layout can only be derived from the `.cfg`. `.data` (dataset pointers) and `.names`
(class labels) are related text files, not model files.

## Sources

Access date 2026-12-04 unless noted.

| Id | Source | Kind | Covers | Notes |
| --- | --- | --- | --- | --- |
| S1 | pjreddie/darknet `src/parser.c` (git f6afaab, cloned 2026-12-14) | official reference | `string_to_layer_type` l.47+, `parse_convolutional`, `read_cfg` l.891-923, `save_weights_upto` l.1019+, `load_*_weights` l.1098-1210, `load_weights_upto` l.1230-1290 (`dontload`/`numload`/`dontloadscales` l.845-847) | "Darknet is public domain" (LICENSE) |
| S2 | pjreddie `src/utils.c` (`strip` l.302-313, `fgetl` l.335+), `src/option_list.c` (`read_option` l.52-68, `option_find` l.91-103), `src/list.c` (`list_insert` l.40-55) | official | cfg line handling, duplicate keys | |
| S3 | AlexeyAB/darknet `src/parser.c`, `utils.c` (`strip` l.424-435), `option_list.c` (git 59596d7, cloned 2026-12-14) | official fork | header 0.2.5, `read_cfg` l.1800-1835, `load_weights_upto` (weight-bearing layer list), `load_shortcut_weights` l.2212, `share_index` l.198-201, `weights_type` l.920 | same licence text |
| S4 | pjreddie `src/convolutional_layer.c` `forward_convolutional_layer` l.458-473, `src/im2col.c` l.16-39 | official | conv weight memory order (gemm operand A = `[n/groups][c/groups*size*size]`) | |
| S5 | Netron `source/darknet.js`, `darknet-metadata.json` (local checkout dd82f5d, 2026-12-04; checkout no longer present) | third-party reader | matching, sibling lookup, shape propagation | MIT. Its conv weights label `[c/groups, n, size, size]` is **wrong** (see Inferences) |
| S6 | hank-ai/darknet README | official continuation | usage only | header not read |
| S7 | `src/thirdparty/pparse/ident/extensions.py:162-175` | project seed | extensions, maintainers | |
| S8 | data.pjreddie.com, AlexeyAB GitHub releases, HF `ggml-org/models-moved/yolo` (2026-12-14) | samples | see Samples | |
| S9 | Reference build of S1 (`tests/labs/darknet/oracle/`) | oracle | forward output of a conv (BN, groups=2) and a connected (BN) layer for known weights | 2026-12-14 |

## Versions

The three int32 are the producer's version, not a format version. Readers compute the `seen` width from them.

| Header (major, minor, revision) | Producer | `seen` width | Evidence |
| --- | --- | --- | --- |
| (0, 1, 0) | older pjreddie | 4 (u32) | E3: tiny.weights, yolov2-tiny-voc.weights (sizes exact) |
| (0, 2, 0) | pjreddie `save_weights_upto` | 8 (`size_t`, LP64) | E3: yolov3-tiny.weights, yolov3.weights (header read, size exact) |
| (0, 2, 5) | AlexeyAB (`MAJOR/MINOR/PATCH_VERSION`) | 8 (u64) | E3: yolov4-tiny.weights (seen = 0) |
| major > 1000 or minor > 1000 | "transposed" (connected weights stored transposed) | pjreddie: 4; AlexeyAB/Netron: 8 | source only; no sample |

Rule to implement: `seen` is u64 iff `major*10 + minor >= 2`, else u32. That agrees with all three readers for every
non-transposed header. For transposed headers pjreddie adds `&& major < 1000 && minor < 1000`. Follow pjreddie
(the writer of record) but record `seen_rule_conflict = True` and keep the header-only parse when the cfg-derived size
does not match. `revision` is never used by any reader. Byte order is host order; all samples are LE.

## Samples

| File | sha256 | Size | Header | Source | License | Produced by |
| --- | --- | --- | --- | --- | --- | --- |
| tiny.weights | f1c3fe6b9bab9af69ae2a090682df3e5b9d83accba69551315f030ce1b37ea81 | 4,185,968 | (0,1,0) seen 204,472,320 | https://data.pjreddie.com/files/tiny.weights | unstated (code public domain) | pjreddie, ImageNet classifier |
| tiny.cfg | 54732dd230c45c22b5a6fe392274d1cbd9e6147bf6640fe76559d5f4bc3c41bf | 1,751 | - | pjreddie `cfg/` | public domain | hand-written |
| yolov3-tiny.weights | dccea06f59b781ec1234ddf8d1e94b9519a97f4245748a7d4db75d5b7080a42c | 35,434,956 | (0,2,0) seen 32,013,312 | https://data.pjreddie.com/files/yolov3-tiny.weights (first 64 B identical at HF `ggml-org/models-moved/yolo/`) | unstated | pjreddie, COCO |
| yolov3-tiny.cfg | 84eb7a675ef87c906019ff5a6e0effe275d175adb75100dcb47f0727917dc2c7 | 1,915 | - | pjreddie `cfg/` | public domain | |
| yolov4-tiny.weights | cf9fbfd0f6d4869b35762f56100f50ed05268084078805f0e7989efe5bb8ca87 | 24,251,276 | (0,2,5) seen 0 | AlexeyAB release `darknet_yolo_v4_pre` | unstated | AlexeyAB |
| yolov4-tiny.cfg | f858e3724962eedf3ac44e3b6cb3f0c3d9ed067c306bb831f539c578b924c90e | 3,231 | - | AlexeyAB `cfg/` | public domain | |
| yolov3.cfg / yolov3.weights | 22489ea3...a953 / not downloaded | 8,342 / 248,007,048 (HEAD) | (0,2,0) (range read) | pjreddie | | size check only |
| yolov2-tiny-voc.cfg / .weights | 1e012b45...e7b6 / not downloaded | 1,456 / 63,471,556 (HEAD) | (0,1,0) (range read) | pjreddie | | size check only |
| `tests/labs/darknet/oracle/{conv,conn}.{cfg,weights}` | in git | 548 / 220 B | (0,2,0) seen 1234 | `check.py gen` | ours | synthetic, seeded |

The cfgs are in git under `tests/labs/darknet/samples/`; the `.weights` are not (4-248 MB).

## Schema and family

- Schema: none; grammar and layout are defined by the C code (S1/S3).
- Netron reader: yes.
- Family: companion-file set. Patterns to copy: scanner `Claim` (`lib/identify.py`) for pairing; `lazy/safetensors`
  (`safetensors.index` members, nested extraction) for a root that depends on a second file.

## Identification

- No magic in either file.
- `.weights`: 3 x int32 LE, then 4 or 8 bytes `seen`, then float32. Plausibility in the head: major, minor, revision
  in `[0, 1000)` (or the transposed form), `(size - header) % 4 == 0`, first floats finite. Decisive only with the
  cfg: `size == header + 4 x total_floats` (E3, 5 real files).
- `.cfg`: after stripping, the first non-blank, non-comment line is `[net]` or `[network]` (S1 `parse_network_cfg`
  requires it), and at least one known layer section follows. `.cfg` alone is far too common to claim.
- Distinguish from: HDF5 `.weights.h5` (`\x89HDF`), Apple `*.espresso.weights` (Netron excludes by name), Python
  `setup.cfg`/INI, other `.weights` files.
- Probe (as in the yannt-lij plan §7): cfg -> `Rank.STRUCTURE` on `[net]`/`[network]` + a known layer section,
  no match on `.cfg` alone; weights -> `Rank.STRUCTURE` only with the `.weights` suffix **and** a plausible header
  (ints in `[0, 1000)` or the transposed form) **and** `(size - header) % 4 == 0`, no match otherwise (the header
  has no signature). The claim with a size-matching cfg is the decisive check. Reason includes the header, e.g.
  `"darknet weights 0.2.0 (seen u64)"`.

## File map

`.weights` (E4 with the cfg: header + tensor spans tile every sample with no gap and no trailing byte):

| Offset | Length | Name | Type/Encoding | Evidence |
| --- | --- | --- | --- | --- |
| 0 | 12 | major, minor, revision | 3 x int32 LE | E3 (5 files) |
| 12 | 4 or 8 | seen | u32 / u64 LE (rule above) | E3 (both widths) |
| 16 or 20 | 4 x N | payload: per-layer float32 tensors in cfg order | float32 LE, no padding | E4 (sizes) + E3 (boundaries) |
| end | 0 | - | no footer | E4 |

A `.weights` longer than the layout gives an opaque `trailing` region; a shorter one is a truncated (progressive)
input. AlexeyAB's loader stops at EOF with a warning (S3). The `partial` command writes the same layout cut after N
layers (`*.conv.N` files).

`.cfg`: one text region; each section spans from its `[header]` line to the line before the next header.

## Structures

### cfg grammar (S1/S2/S3, identical in both forks except `strip`)

- Lines: `fgetl` reads a line of any length; the trailing `\n` is not required on the last line.
- `strip` removes **every** space, tab and `\n` anywhere in the line; AlexeyAB also removes `\r` (S3 utils.c:431),
  pjreddie does not (so CRLF values keep a `\r` there). Follow AlexeyAB/Netron (remove `\r`) and record
  `crlf = True` on the root.
- After stripping, by first character: `[` starts a section (type = whole stripped line, e.g. `[convolutional]`);
  empty, `#` or `;` lines are skipped; anything else goes to `read_option`.
- `read_option` splits at the first `=`. Line without `=`: stored as a key with a NULL value, no message.
  Line whose only `=` is its last character (`key=`): "Config file error" message, dropped. Both are non-fatal.
  An option before the first section dereferences NULL in both forks (crash).
- Duplicate keys: `list_insert` appends and `option_find` walks from the front, so the **first** value wins
  (S2, both forks).
- Values have no inline comments; numeric options use `atoi`/`atof` (leading numeric prefix).
- Section aliases (S1 `string_to_layer_type`): `[conv]`=`[convolutional]`, `[deconv]`, `[conn]`=`[connected]`,
  `[max]`=`[maxpool]`, `[avg]`=`[avgpool]`, `[soft]`=`[softmax]`, `[network]`=`[net]`, `[lrn]`=`[normalization]`.
  AlexeyAB: `[reorg3d]` (new) vs `[reorg]` (old), `[Gaussian_yolo]`, `[scale_channels]`, `[sam]`, `[implicit]`,
  `[conv_lstm]`, `[local_avgpool]`, ...

### Payload per layer (float32, in this order)

| Layer | Tensors in file order (shape) | Evidence |
| --- | --- | --- |
| convolutional | `biases[n]`; if `batch_normalize` and not `dontloadscales`: `scales[n]`, `rolling_mean[n]`, `rolling_variance[n]`; `weights[n, c/groups, size, size]` | E3: reference output (S9, groups=2, BN), real-file variance positivity (45 slices), sizes |
| connected | `biases[out]`; `weights[out, in]` (in = c*h*w of the input); if `batch_normalize`: `scales[out]`, `rolling_mean[out]`, `rolling_variance[out]` | E3: reference output (S9) |
| deconvolutional (pjreddie only) | as convolutional | source only |
| batchnorm | `scales[c]`, `rolling_mean[c]`, `rolling_variance[c]` | source only |
| local, rnn, gru, lstm, crnn, conv_lstm | nested connected/convolutional blocks in a fixed order (S1:1258-1290, S3 loop) | source only; out of v1 |
| AlexeyAB `shortcut` with `weights_type` != none, `implicit`, conv with `share_index` (no weights) | fork-only | source only; out of v1 |
| everything else (maxpool, avgpool, route, shortcut, upsample, yolo, region, detection, dropout, softmax, cost, reorg, ...) | none | E3 (sizes) |
| any layer with `dontload=1` | none (skipped by every reader) | source |
| pjreddie conv with `numload=k` | `n` replaced by `k` for the load (AlexeyAB ignores the option) | source only |

The writer (`save_weights`) writes exactly what the reader reads: loading then saving a file is byte-identical (E3, S9).

### Shape propagation (channels are what matter for byte counts)

Input `[net]` `channels`, `height`, `width`. Confirmed by exact totals on 5 cfgs (tiny, yolov2-tiny-voc, yolov3-tiny,
yolov3, yolov4-tiny), E3:

- convolutional: `c' = filters`; `pad=1` means `padding = size/2`, else `padding` (default 0); `stride_x`/`stride_y`
  override `stride`; `h' = (h + 2*padding - size)/stride_y + 1`.
- connected: `c' = output`, `h' = w' = 1`; its `in = c*h*w`.
- maxpool: `c` unchanged; `padding` default `size-1`; `h' = (h + padding - size)/stride + 1`.
- avgpool: `h' = w' = 1`.
- route `layers=a,b,...`: negative = relative to the current layer; `c' = sum(c_i) / groups` (AlexeyAB
  `groups`/`group_id`, E3 on yolov4-tiny); `h, w` from the first layer.
- upsample: `h*stride, w*stride` (negative stride divides). reorg (old): `c*s*s, h/s, w/s`.
- shortcut, yolo, region, detection, dropout, softmax, cost: pass-through.

## Tensors

- Names: `<layer index>.<biases|scales|rolling_mean|rolling_variance|weights>` (layer index counts sections after
  `[net]`, from 0).
- dtype `F32` always; offset = header + 4 x (floats before); no alignment.
- Shapes are logical NCHW-style `[n, c/groups, k, k]` (conv) and `[out, in]` (connected), C order (E3).
- Transposed headers (> 1000): connected weights stored `[in, out]` (source only).

## Graph

Source-stated (not checked on bytes beyond the channel propagation, which uses the same edges):

- Nodes: cfg sections after `[net]`, in order; op = section type (canonical alias name); attributes = options.
- Edges: layer i reads layer i-1 (layer 0 reads the `[net]` input), except `route` (concatenate the listed layers),
  `shortcut from=k` (adds layer k to layer i-1). Detection heads (`yolo`, `region`, `detection`) are outputs.
- Graph inputs: `[net]` input `[channels, height, width]`; outputs: every yolo/region/detection layer, else the last.
- `$name` variable substitution (Netron) was not found in S1/S3 `read_cfg`; treat `$...` values as plain strings.

## Provenance metadata

Header `(major, minor, revision)` identifies the writer family (0.1.0 / 0.2.0 pjreddie, 0.2.5 AlexeyAB); `seen` is
the training image counter. cfg comments only. No timestamps or tool strings.

## Companion files and dependencies

- The `.cfg` is required to lay out the `.weights`. Pairing: same stem (Netron); Darknet itself takes both paths on
  the command line. `.names`/`.data` are optional and not model data.
- No container; no `pparse-cont` task.

## Schemas

None.

## Inferences

| Claim | Evidence | Counter-evidence checked |
| --- | --- | --- |
| `seen` width u32 for (0,1,0), u64 for (0,2,0)/(0,2,5) | E3: 5 real files, cfg-derived size exact; a wrong width breaks the equality by 4 | transposed headers not sampled |
| Conv payload order and `[n, c/groups, k, k]` weights | E3/E5: reference Darknet forward output equals numpy with OIHW (max err 7.1e-06); `[c/groups, n, k, k]` (Netron label) err 18.8; OHWI err 24 | groups=2 and BN included |
| Connected payload order b, W, s, m, v and W `[out, in]` | E3: reference output err 2.4e-06; `[in, out]` err 1.17 | - |
| Per-tensor boundaries in real files | E3: every BN `rolling_variance` slice > 0 in tiny (15), yolov3-tiny (11), yolov4-tiny (19); shifting all boundaries by one float makes 4/15, 3/11, 11/19 fail; all floats finite | - |
| Channel propagation rules incl. AlexeyAB route groups | E3: exact totals for 5 cfgs (3 with weights, 2 with HEAD sizes) | - |
| First-wins duplicates; no-`=` lines kept with NULL value; `key=` dropped | source (identical code in both forks) | not run |
| Save == load layout | E3: reference load + save is byte-identical (2 files) | - |

## pparse parser

`lazy/darknet/meta.py` (pure layout engine: cfg grammar helpers, per-layer `LayerSpec`/`TensorSpec`, `plan_layout`, `graph`),
`lazy/darknet/cfg/` (cfg parser: one line per step, section/option nodes), `lazy/darknet/` (weights parser: Header, Seen,
CfgSetup, one Layer per step, tensors as UNLOADED data nodes), `view/darknet.py` (`Darknet`, `DarknetCfg`, `DarknetTensor`),
`cli/pparse_darknet.py` (`view`, `cfg`, `layers`), tests `tests/unit/test_darknet_parser.py` + `fixtures_darknet.py`.

- The weights parser finds its cfg from a group member, the `cfg` option, or the sibling `<stem>.cfg`; with none it reports
  the header and one opaque payload. The `claim` pairs a same-stem cfg (STRUCTURE) or a lone cfg + lone weights file whose
  expected size matches (STRUCTURE), is shorter (MAGIC), or is longer (no claim).
- Tensor data nodes are positioned with `data.open(abs_offset)`: `Range.seek` clamps to the end of a truncated file, so
  `ctx.reader().seek()` mis-positions nodes on resume.
- Known limitation: a cfg truncated exactly at a line end is indistinguishable from a complete shorter cfg, so the cfg parser
  is not in the generic resume-against-truncated tests.
- Unsupported layers (rnn, gru, lstm, local, ...) raise `UnsupportedFormatException` with the layer index.
- Decisions D1-D3 and D5 of the plan were implemented as recommended and confirmed by the user on 2026-12-22.
- Verified: the generated yolov3 / yolov3-tiny cfgs reproduce the totals above; the real yolov3-tiny weights match
  `expected_bytes`; a numpy forward over the parsed tensors reproduces the oracle outputs.

## Open questions / next session

- hank-ai/darknet V3+ header and any layout change; a transposed (> 1000) header sample.
- Weights files that use `[shortcut] weights_type`, `share_index`, `flipped`, `cbn` or `[implicit]`: laid out from the reference
  source only. A wrong rule would show as a size mismatch.
- RNN/GRU/LSTM/local/conv_lstm nested order (out of v1 scope).
- 32-bit pjreddie build writing (0,2,0) with a 4-byte `seen` (would only show as a 4-byte size mismatch).
- Where `.model` as a Darknet extension (ident) comes from.

## AlexeyAB layers (2026-12-22)

From AlexeyAB `parser.c` and the `*_layer.c` files (master, read 2026-12-22). Sizes computed from the public cfgs equal the published
release assets exactly (E4): yolov4 257,717,640; yolov4-csp 211,944,840; yolov4-p5 283,669,892; yolov7 147,898,248; yolov7-tiny
24,967,560. Only the size was compared; these weights were not downloaded. `enet-coco`, `csresnext50-panet-spp`,
`Gaussian_yolov3_BDD` and `yolov4-tiny-3l` cfgs lay out without errors, with no published size to compare.

| Section or option | Weights in the file | Output shape |
| --- | --- | --- |
| `[scale_channels]`, `[sam]` | none | that of the layer `from` names |
| `[Gaussian_yolo]`, `[empty]`, `[silence]` | none | unchanged |
| `[shortcut] weights_type` | `per_feature`/`per_layer`: one float per input; `per_channel`: inputs x channels | unchanged |
| `[implicit]` | filters x atoms floats | (filters, atoms, 1); reads no input |
| `[convolutional] share_index` | none (another layer's) | as usual |
| `[convolutional] cbn=1` | as `batch_normalize` | as usual |
| `[convolutional] flipped=1` (both forks) | stored transposed: `[c/groups*size*size, filters]` | as usual |

`local`, `rnn`, `gru`, `lstm`, `crnn`, `conv_lstm` and `deconvolutional` still end the layout; the layers before them stay usable, and
`graph()` returns them with the reason in `errors`. `Darknet.regions()` and `coverage()` name every byte.

## Test vectors

| Sample | Header | data_start | layers | tensors | floats | size | coverage |
| --- | --- | --- | --- | --- | --- | --- | --- |
| tiny.cfg + tiny.weights | (0,1,0) | 16 | 22 | 77 | 1,046,488 | 4,185,968 | 100 % |
| yolov3-tiny | (0,2,0) | 20 | 24 | 59 | 8,858,734 | 35,434,956 | 100 % |
| yolov4-tiny | (0,2,5) | 20 | 38 | 99 | 6,062,814 | 24,251,276 | 100 % |
| yolov3 (cfg only) | (0,2,0) | 20 | 107 | 366 | 62,001,757 | 248,007,048 | - |
| yolov2-tiny-voc (cfg only) | (0,1,0) | 16 | 16 | 42 | 15,867,885 | 63,471,556 | - |
| oracle conv.cfg | (0,2,0) | 20 | 1 | 5 | 132 | 548 | 100 % |
| oracle conn.cfg | (0,2,0) | 20 | 1 | 5 | 50 | 220 | 100 % |

yolov3-tiny layer 0 (conv, BN, 16 filters, 3x3, c=3): biases @20 (16 floats), scales @84, rolling_mean @148,
rolling_variance @212, weights @276 `[16, 3, 3, 3]` (432 floats); layer 1 starts at 2,004.
