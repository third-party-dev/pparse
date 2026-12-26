# FORMAT: dot

Status: graph   Updated: 2026-12-22
(researched = from sources only, nothing confirmed on bytes)
Blocked: none
Producer(s): Graphviz (`dot -Tdot` / `-Tcanon`, any tool that writes DOT text), plus graph-export helpers of ML frameworks (ONNX `net_drawer.py`, PyTorch `torch.fx` `FxGraphDrawer`)        Extensions: .dot (also .gv in the wild, not in ident)        Backlog: TASK-33

Resolution: "dot" is the Graphviz DOT graph-description language, a generic
UTF-8 text language for graphs. It is NOT a distinct AI model format. It
carries no tensors, no weights and no operator attributes beyond what a
human-oriented exporter chose to print into node labels. The only AI relevance
is that several frameworks can export a model's operator graph as a DOT file
for visualization, and Netron can display such files (`source/dot.js`). The
"Neural network graph export" in the name in `ident/extensions.py:220` is
therefore a use case, not a format. Recommended treatment: a low-priority
"text graph" parser/identifier (Graph tier only, lossy, heuristic op-type
recovery), not a model-format parser. It is also not a duplicate of another
task, but it is a text-language task closer to the `lazy/json` / `lazy/xml`
parsers than to any binary container.

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| https://graphviz.org/doc/info/lang.html (accessed 2026-12-04, via fetch summary) | official | DOT grammar: optional `strict`, `graph`/`digraph`, optional ID, `{ stmt_list }`; node/edge/attr statements, `ID = ID`, subgraphs (anonymous allowed, edges may connect subgraphs); ports with compass points; keywords case-independent; four ID forms (alnum, numeral, double-quoted string with only `\"` as escape, HTML string in `<...>`); comments `//`, `/* */`, `#`; UTF-8 default, Latin1 via `charset` attribute; quoted strings may span lines with backslash-newline and be joined with `+`; page is silent on BOM, extension and MIME type | fetch returns a summary, so quotes are not verbatim; line numbers n/a |
| https://gitlab.com/graphviz/graphviz/-/raw/main/LICENSE (accessed 2026-12-04) | official | Graphviz license: Eclipse Public License v2.0 (first line "Eclipse Public License - v 2.0") | the tool's license; the language itself has no license |
| https://graphviz.org/doc/info/command.html (accessed 2026-12-04) | official | `dot -Tsvg input.dot`; default output is "attributed dot"; reads stdin without input files | does not mention `.gv`, `-Tcanon` or `-Txdot` by name; no extension recommendation found |
| Netron `source/dot.js` (local checkout dd82f5d, accessed 2026-12-04) | RE (third-party reader) | detection (`dot.js:5-24`), `digraph`-only support (`dot.js:33-35`), tokenizer and recursive-descent parser written to the Graphviz language page (`dot.js:306` cites it), heuristics that recover op types from labels (below) | Netron license MIT (Lutz Roeder). Registered at `source/view.js:7338` for `.dot` only, with a regex content match |
| Netron `test/models.json` (local checkout, accessed 2026-12-04) | RE | 13 `type: dot` test entries (names in Samples) | URLs are GitHub issue attachments zips |
| https://raw.githubusercontent.com/onnx/onnx/v1.16.0/onnx/tools/net_drawer.py (downloaded 4.9 KB to scratchpad, accessed 2026-12-04) | official | ONNX exporter via `pydot` `write_dot` (l.150); node name pattern `<name>/<op_type> (op#<id>)` or `<op_type> (op#<id>)` followed by `\n inputN <name>` / `\n outputN <name>` lines (l.57-64); op style `shape: box` (l.27), blob style `shape: octagon` (l.33); header SPDX Apache-2.0 | explains the `(op#N)` regexes and the octagon-collapsing heuristic in Netron `dot.js:142-150,173` |
| https://raw.githubusercontent.com/pytorch/pytorch/main/torch/fx/passes/graph_drawer.py (accessed 2026-12-04, via fetch summary) | official | `FxGraphDrawer`: `pydot` graphs; record-shaped node label beginning `{name=%<node>|op_code=<op>\n` then `target=`, `args=(...)`, `kwargs={...}`, `num_users=`, tensor metadata; parameter/buffer pseudo-nodes `op_code=get_parameter` / `buffer\l` (matches Netron `dot.js:96-135`) | summary only; exact label syntax unconfirmed |
| Netron `source/mlir.js`, `gguf.js`, `onnx.js` etc. match the grep for "dot" | n/a | incidental (the word "dot" in other contexts: dot product, `.dot` strings) | not DOT readers; only `source/dot.js` is |

Netron reader: yes (`source/dot.js`, 662 lines; text, not binary; no bundled schema, none exists).

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| No file version, no magic, no header. The language is unversioned (Graphviz language page); graph variants are `graph` (undirected, edge op `--`) and `digraph` (directed, `->`), optionally `strict` | n/a | n/a | see Samples |

Netron accepts only `digraph` (`dot.js:33-35` throws for `graph`).

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| 108 local files `tests/labs/rust/refs/ignored/mir_dump/*.regioncx.{all,scc}.dot` (the `mir_dump` directory holds 5376 files in total, mostly `.mir`; `find` by name only) | not computed | 116 B (smallest, e.g. `reftests.allocator-ALLOCATOR.-------.nll.0.regioncx.all.dot`) up to larger ones (not measured) | n/a | rustc `-Z dump-mir` NLL region-inference dump of the `reftests` crate (generated by the user's Rust lab) | n/a (compiler output) | rustc nightly dump; not a model graph at all |
| Netron test set: `chart_fr1.dot`, `dataflow.dot`, `edges.dot`, `fg.dot`, `homekey.dot`, `nth.dot`, `pilot.dot` | not fetched | not fetched | n/a | https://github.com/user-attachments/files/17928647/chart_fr1.dot.zip etc. (GitHub issue attachments, `test/models.json:1968-2015`) | unknown | generic Graphviz graphs, not model exports (by name; unverified) |
| Netron test set: `EfficientDet-d0.onnx.dot`, `gpt2-10.onnx.dot` | not fetched | not fetched | n/a | https://github.com/user-attachments/files/17180084/EfficientDet-d0.onnx.dot.zip, https://github.com/user-attachments/files/17180085/gpt2-10.onnx.dot.zip | unknown | probably ONNX `net_drawer.py` output (names suggest it; unverified) |
| Netron test set: `resnet18.dot` (asserted 71 nodes), `mobilenetv1.dot`, `mb_v1_ssd_with_flag.dot`, `squeezenet.dot` | not fetched | not fetched | n/a | https://github.com/user-attachments/files/17175694/resnet18.dot.zip, `.../17928510/mobilenetv1.dot.zip`, `.../17928515/mb_v1_ssd_with_flag.dot.zip`, `.../17928516/squeezenet.dot.zip` | unknown | model graph exports (producers unknown) |

- Small sample generation: trivial. Hand-write or run `dot`/pydot; `python -m onnx.tools.net_drawer` equivalent via `net_drawer.py -input m.pb -output m.dot` for a real ONNX example; `torch.fx.passes.graph_drawer.FxGraphDrawer(gm, "name").get_dot_graph()` for a torch.fx one (docs say `write_svg`; pydot also offers `write_raw`/`write_dot`, unverified for fx).
- No DOT sample from an ML model producer is local.

## Schema and family
- Schema: none as a data schema. A formal grammar exists on the Graphviz language page (official, text/BNF-like). Shippable: not applicable (nothing to ship; the grammar is simple enough for a hand-written tokenizer and recursive-descent parser, as Netron does).
- Netron reader: yes (`source/dot.js`).
- Family (§4 catalog): none(text graph description language). Closest in-repo patterns: `lazy/json` and `lazy/xml` (tokenizer-driven text parsers; read by name only, not opened) for state design and `Rank.MAGIC` identification by extension plus content regex; no binary container is involved.

## Identification
- Magic / signature: none. Content signature is textual: after optional comments/whitespace, optional `strict`, then `digraph` or `graph` (keywords are case-independent per the language page), optional ID, then `{`. Netron checks only `digraph`, case-sensitively, within the first 64 lines of the first 64 KiB, skipping lines starting `//` or `#` (`dot.js:7-18`); the regex in `view.js:7338` (also copied into a comment at `ident/extensions.py:219`) is `^\s*(\/\*[\s\S]*?\*\/|\/\/.*|#.*)?\s*digraph\s*(<id>)?\s*{` with the `m` flag. Evidence level for any claim here: E1 (documents) plus local fingerprint check below (E4 on one tiny non-model sample).
- Cheap structural checks (<=4 KiB head): text decodes as UTF-8 (BOM handling unspecified by the Graphviz page); a `digraph|graph [ID] {` header appears before the first non-comment, non-blank token; no NUL bytes. Tail (<=4 KiB): last non-whitespace byte should be `}` (observed in the local sample; not guaranteed if followed by a trailing comment).
- Distinguish from: other brace languages. Notably, rustc, Bazel, CMake (`--graphviz`) and many compilers emit DOT, so detecting DOT says nothing about being an AI model. To call a DOT file a model graph one needs a second-level heuristic: node names/labels matching the exporter patterns in Structures (e.g. `op_code=`, `(op#N)`, `name: x type: y`). Do not confuse with the `.dot` extension of Word templates (`.dot`, OLE2 compound file magic `D0 CF 11 E0 A1 B1 1A E1` - from general knowledge, unconfirmed; a probe must reject binary/NUL content).
- Probe design: Rank.MAGIC when extension is `.dot` or `.gv` and the head matches the header pattern; Rank.EXTENSION for `.dot` or `.gv` alone; add `.gv` (absent from `ident/extensions.py:218`). Optionally accept an `strict` prefix and `graph` (undirected), which Netron rejects. Weak signal for "model graph": the exporter patterns above, put in `Match.reason`. The probe must reject OLE2 and any file with NULs.

## File map
not covered in breadth pass (text file; no regions. A "map" is a token/statement stream, not byte regions)

## Structures
Source-stated outline only (language page and Netron `dot.js`; unconfirmed on bytes).

- Statements: node (`ID [attrs]`), edge (`ID -> ID [-> ...] [attrs]`; groups `{a b} -> c` supported by Netron only if every member is a plain node, `dot.js:357-363`), attribute defaults (`graph|node|edge [attrs]`), assignments `ID = ID`, subgraph. Netron parses subgraphs but, in the lines read (`dot.js:347-367`), does not appear to add them to the statement list; subgraph/cluster structure is therefore dropped by that reader (unconfirmed, code only skimmed).
- Strings: Netron's tokenizer does not process `\"` escapes (it ends a quoted string at the next `"`) and its HTML-string branch is attached with `} if (` rather than `else if` (`dot.js:578-585`); treat Netron as a heuristic reader, not a conformance oracle. IDs after `$` or containing `.`/`*` are accepted by Netron (`dot.js:599`) beyond the language page.
- Exporter conventions Netron recovers (all heuristics on labels or names; evidence from Netron code plus the two exporter sources):
  - ONNX `net_drawer.py`: node name `[<name>/]<OpType> (op#<n>)` then `\n inputK <tensor>` / `\n outputK <tensor>` lines; box-shaped op nodes, octagon-shaped blob nodes (`net_drawer.py:27,33,57-64`; Netron `dot.js:142-150,173`). Netron collapses plain octagon nodes into edges.
  - torch.fx `FxGraphDrawer`: record label `{name=%x|op_code=...\n...|target=...|args=(...)|...}`; Netron maps `call_module`, `call_function`, `get_parameter*`, `buffer\l` (`dot.js:92-135`). Parameter/buffer nodes with exactly one consumer become initializers (`dot.js:185-192`); their type is read from a `type=` attribute of form `<dtype>[<json shape list>]` (`dot.js:258-271`, `JSON.parse` of the bracket part).
  - A third pattern `name: <id> type: <Type>` as the whole label (`dot.js:133`); producer unknown.
- Edges carry the tensor/value identity as the source node name (`dot.js:164-169`); real tensor names, dtypes and shapes are generally absent from DOT exports except fx metadata.

## Tensors
not covered in breadth pass. Plainly: DOT holds no tensor data. At most a text dtype/shape annotation per node (torch.fx label, Netron `dot.js:258-271`). No data offset/length exist. Nothing to map to the dtype registry beyond free-text dtype names in labels (e.g. `torch.float32`; Netron keeps `dtype.split('.').pop()`, `dot.js:263`).

## Graph
- Node record: statement `ID [k=v,...]`; op type is not a field. It must be recovered from label text by exporter-specific regexes (see Structures); fallback op type = node ID (`dot.js:155-156`).
- Edge encoding: by node names (`A -> B`), order of appearance in the file; ordered inputs only by edge order; no port semantics in the ML exporters seen.
- Graph inputs/outputs, subgraphs, control flow: not represented; subgraphs are visual clusters. Netron reports no graph inputs/outputs for DOT (`dot.Graph` sets empty `inputs`/`outputs`, `dot.js:53-54`).
- For decision-3 (Graph view): graph is a flat node+edge list, lossy, with op type stored as human-readable label strings.

## Provenance metadata
Graph name (the ID after `digraph`), graph-level attributes (e.g. `rankdir`), and for fx the source file:line stack trace in labels. No producer/version field in the language. Exporter identity can only be inferred from label conventions.

## Companion files and dependencies
none. No pparse-cont tasks needed: DOT is plain text; a DOT file may be compressed by user (`.dot.gz`, `.dot.zip`: Netron's test set ships them as `.zip`), which pparse's existing `gzip`/`zip` parsers already cover.

## Schemas
none.

## Inferences
- Fingerprint check, local sample `tests/labs/rust/refs/ignored/mir_dump/reftests.allocator-ALLOCATOR.-------.nll.0.regioncx.all.dot` (116 bytes, so head = tail = whole file; read within the 4 KiB limit): text begins `digraph RegionInferenceContext {`, then two node statements of the form `r0[label="..."][shape="box"];` (two attribute lists in sequence), ends with `}` + `\n`; no BOM, 4-space indent, LF line endings. Matches the Netron/ident header pattern. Evidence level: E3 (consistent with the documented grammar and exact regex match, but a single trivial sample). Notably this is a rustc compiler dump, so it also demonstrates the main false-positive risk: DOT files are not necessarily ML. Consecutive attribute lists `[a][b]` are valid DOT (grammar allows `attr_list` repetition) and a parser must support them.
- Status stays `researched` (not `identified`) because the sample is not an AI artifact.
- `ident/extensions.py` entry (`:217-229`) says maintainer "Open source GraphViz community" and links `https://github.com/ellson/graphviz`; current upstream is at https://gitlab.com/graphviz/graphviz (license fetch above). The `ellson/graphviz` repository link was not re-checked and may be a stale mirror; unconfirmed. No contradiction on the extension; `.gv` is missing from the entry.

## Open questions / next session
- Decide whether pparse should handle DOT at all. Suggested answer: no Phase B byte work; at most (a) add `.gv` and a content probe to `ident`, and (b) a small tokenizer/parser into the Graph view if a user asks for visualization-export ingest.
- Verify against real exporter output: ONNX `net_drawer` and torch.fx label formats on a generated sample (fx label syntax only known from a fetch summary); TFLite converter graphviz dump naming (the `(op#N)` pattern is verified for ONNX only, so it is not TFLite).
- Check Netron's treatment of subgraphs and clusters in code (skimmed only).
- BOM / UTF-16 handling and `charset=latin1` in real files (language page silent on BOM).
- Confirm `.dot` vs Word-template OLE2 collision and that the existing identify layer would reject it by content.
- Large DOT files (model graphs with thousands of nodes) and HTML-like labels (`<...>`) in exporters: not examined.

## Test vectors
Sample `reftests.allocator-ALLOCATOR.-------.nll.0.regioncx.all.dot`: 116 bytes, 1 digraph named `RegionInferenceContext`, 2 node statements (`r0`, `r1`), 0 edges, 100% parseable by a DOT grammar. Not an AI sample.

Priority note: Phase A: status=researched schema=none netron=yes samples=local blockers=none family=none(text graph description language) effort=S -- not a distinct model format: generic Graphviz text graph language with no tensors; at most a low-priority Graph-only text parser plus `.gv`/content probe.

## Implementation (2026-12-22)

Code: `lazy/dot` (tokenizer + one statement part per state step, resumable), `view/dot.py`; CLI `pparse dot view`.
Oracle: Graphviz `dot -Tjson0`, ONNX `net_drawer.py` (v1.16.0; removed from later onnx) and torch 2.16 `FxGraphDrawer`
(`tests/labs/dot/make_samples.py` -> `tests/data/dot/`).

- Node, edge, subgraph names and counts match Graphviz: strict graphs, chains, ports, subgraphs as edge ends,
  default attributes, joined and continued strings, HTML labels, comments, undirected graphs.
- ONNX drawings: octagon value nodes are folded into edges. torch.fx: op codes, targets, graph inputs/outputs and
  parameter dtype/shape from labels. Other DOT files give nodes and edges with no op type.
- Only the first graph of a file is read; the rest is an opaque region.

Not done: `charset=latin1` (text is read as UTF-8); label escapes such as `\n` are kept as written.
