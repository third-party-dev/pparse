# FORMAT: lasagne

Status: graph   Updated: 2026-12-23
(graph = layers, edges and parameter bytes checked on one public model, see Implementation)
Blocked: none for joblib since 2026-12-10 (TASK-101: `lazy/pickle` reads joblib inline arrays, option `joblib`, default on; compressed joblib files go through the zlib/gzip/bzip2/xz/lzma-alone/lz4 container parsers; see FORMAT-joblib.md). Was: needs a joblib-aware step in front of `lazy/pickle` for `.joblib` files (same dependency as FORMAT-sklearn.md); Theano objects inside the pickle need class-name-level handling only
Producer(s): `pickle.dump` / `joblib.dump` of a `nolearn.lasagne.NeuralNet`        Extensions: `.pkl`, `.pickle`, `.joblib`, `.model`, `.pkl.z`, `.joblib.z`        Backlog: TASK-97

Resolution: Lasagne is a Theano-based neural-network library and has **no file format**. The artifact Netron
opens is a Python pickle of a **nolearn** wrapper, `nolearn.lasagne.base.NeuralNet`, which holds the layer
graph (`layers_`) whose parameters are Theano shared variables. (Lasagne's own recommended weight format is a
NumPy `.npz`/pickle of parameter *values* only, which has no graph: not what Netron reads and not covered
here.) Both libraries are unmaintained (nolearn: last push 2023-07-06; Lasagne: 2022-03-26, per the GitHub
API). `ident/extensions.py` has an entry (l.378-390) and nothing more. Found missing by the Netron gap list
(TASK-81). Low priority for that reason.

Priority note: Phase A: status=researched schema=none netron=yes samples=none blockers=container:joblib family=pickle-based (`lazy/pickle`) effort=M

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| Netron `source/lasagne.js` (189 lines), `source/lasagne-metadata.json` (local checkout 280e6cc7, accessed 2026-12-09) | RE (third-party reader) | detection (`lasagne.js:8-14`): unpickled root has class `nolearn.lasagne.base.NeuralNet`; graph build (l.30-72): iterates `model.layers`, uses `model.layers_[name]`, inputs from `layer.input_layer`, shapes from `input_shape`, `lasagne.layers.input.InputLayer` as graph inputs, **`model._output_layer`** (singular) as output; parameters recognised as `theano.tensor.sharedvar.TensorSharedVariable` (l.110) | MIT. Registered `['.pkl', '.pickle', '.joblib', '.model', '.pkl.z', '.joblib.z']` at `view.js:7294`; module marked `// Experimental` |
| https://raw.githubusercontent.com/dnouri/nolearn/master/nolearn/lasagne/base.py (accessed 2026-12-09; 35300 bytes) | official | `class NeuralNet(BaseEstimator)` (l.205; `BaseEstimator` is scikit-learn's, so a pickled `NeuralNet` may carry `_sklearn_version` like FORMAT-sklearn.md, **unchecked**), `layers_` (a `Layers` OrderedDict keyed by layer name, l.65, 222, 525-533), `_output_layers` (**plural**, l.483, 540, 615). The `__getstate__` at l.116 belongs to `BatchIterator` (drops `X`, `y`), not to `NeuralNet`: whether `NeuralNet` pickles keep training data was not determined | MIT (GitHub API) |
| https://lasagne.readthedocs.io/ , https://github.com/Lasagne/Lasagne (from `ident/extensions.py`) | official | library docs; license reported as NOASSERTION by the GitHub API (the repo has a MIT-style LICENSE file; not read) | not fetched |
| FORMAT-numpy.md / FORMAT-sklearn.md (this repo) | internal | joblib and pickle-with-ndarray background | |

Netron reader: yes.

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| none declared in the file | nolearn (last release unknown here), Lasagne, Theano | **Netron reads `model._output_layer` (singular) but nolearn's source has `_output_layers` (plural)**: either nolearn versions differ, or Netron targets an older release. Phase B must check on a sample | none |

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| none local; none located | | | | | | |

Building one needs Theano, Lasagne and nolearn in a CPU-only Python (old-Python constraints; Theano is unmaintained: an old Python environment in docker with `--network none` for running, no GPU): a `NeuralNet(layers=[('input', InputLayer), ('dense', DenseLayer), ('output', DenseLayer)], ...)` then `pickle.dump(net, f)`. Public samples were not searched.

## Schema and family
- Schema: none (Python object layout).
- Netron reader: yes.
- Family (§4): pickle object stream; parser to copy `lazy/pickle` and `lazy/pytorch`'s module-tree extraction.

## Identification
- Magic / signature: none specific. Pickle start bytes (see FORMAT-sklearn.md). The format is identified by `GLOBAL nolearn.lasagne.base NeuralNet` as the root object's class, found statically in the opcode stream; secondary signals: strings `lasagne.layers.input`, `InputLayer`, `theano.tensor.sharedvar`, `TensorSharedVariable`.
- Distinguish from: sklearn pickles (module prefix), plain Lasagne parameter dumps (list of ndarrays, no `NeuralNet`), PyTorch legacy pickles.
- Probe design: Rank.MAGIC (pickle plus the `nolearn.lasagne.base` class reference in the head); `supersedes` the generic pickle parser.

## File map
Not sourced: a pickle opcode stream (see FORMAT-sklearn.md), with joblib inline arrays for `.joblib`.

## Structures
From Netron's reader (unconfirmed on bytes): `NeuralNet` instance state with `layers` (ordered list of (name, class) or built layers), `layers_` (ordered dict name to layer instance), `_output_layer`/`_output_layers`; each layer instance has `name`, `input_layer` (back-reference to the previous layer instance), `input_shape`, hyper-parameters, and parameter attributes (Theano shared variables: `W`, `b`, ...). The graph is a chain or DAG of object references inside one pickle (BINPUT/BINGET memo indices are the edges).

## Tensors
Parameters are `theano.tensor.sharedvar.TensorSharedVariable` objects whose value is an ndarray held in the variable's container; their dtype and shape come from the pickled ndarray (see FORMAT-sklearn.md Tensors). Exact attribute path to the ndarray inside the shared variable's pickled state is not read in this pass.

## Graph
Layers are the nodes; the layer class (`lasagne.layers.dense.DenseLayer`, `lasagne.layers.conv.Conv2DLayer`, ...) is the op type (Netron keys `lasagne-metadata.json` on the dotted class name). Edges are `input_layer` references (and `incomings` lists for merge layers, per nolearn base.py l.585). Graph input: `InputLayer.shape`; output: `_output_layer(s)`.

## Provenance metadata
Class module paths (library versions are not stored); nolearn hyper-parameters (`update`, `objective`, `max_epochs`, ... on the `NeuralNet`); no timestamps known.

## Companion files and dependencies
- joblib step (see FORMAT-sklearn.md; `pparse-cont: joblib` not created in this pass).
- Whether a pickled `NeuralNet` contains training data (`X`, `y`) is unknown: nolearn's `__getstate__` that drops them is on `BatchIterator` (base.py l.116), not on `NeuralNet`. Check on a sample (it affects file size and what is worth parsing).
- Nothing is executed; Theano class references stay as names.

## Schemas
None.

## Inferences
| Claim | Evidence | Counter-evidence checked |
| --- | --- | --- |
| The artifact is a pickle of `nolearn.lasagne.base.NeuralNet` whose `layers_` hold the graph. | E1: Netron's detection and graph code plus nolearn's source; no pickle read. | the `_output_layer` vs `_output_layers` name mismatch (see Versions) |

## Open questions / next session
- Resolve the singular/plural `_output_layer` question on a real file and in nolearn's git history.
- Locate a public pickled nolearn model or build one in an old-Python docker.
- Shape of a pickled `TensorSharedVariable` (what the ndarray reference path is) and whether the pickle is protocol 2 (Python 2 era) with `str`/`unicode` quirks.
- Whether the project is worth the effort given both libraries are archived: confirm with the user before Phase B.

## Test vectors
- Public `net2.pkl` (Aabglov/LasaganeTest, 2,963,799 bytes, no license: local only, `LASAGNE_SAMPLE=<path>`):
  9 layers, 8 edges, 10 parameters.
- Committed: `tests/data/lasagne/net-p2.pkl`, `net-p4.pkl`, `net.joblib` (written by stand-in classes).

## Implementation (2026-12-22)

Code: `lazy/lasagne` (pickle delegation), `view/lasagne.py`; CLI `pparse lasagne view`.

- Checked on Netron's public `net2.pkl` (Aabglov/LasaganeTest, protocol 4, no license: local only,
  `LASAGNE_SAMPLE=<path>`): 9 layers, 8 edges, 10 parameters with their bytes. That model uses `_output_layer`
  (singular); `_output_layers` is also accepted.
- Parameter arrays are at `W.container.storage[0]`; layer links are the `input_layer` objects in `layers_`.
- Committed fixtures (protocols 2 and 4, joblib) are written by stand-in classes
  (`tests/labs/lasagne/make_samples.py`): Theano no longer installs. Protocol 2 from a real Python 2 stack is unverified.
- Pickle parser additions: `ADDITEMS` and `FROZENSET` (the real model holds sets). Nothing is imported or executed.

Dictionaries keyed by objects (`params`) pass the audit and survive XML since 2026-12-23 (yannt-yq92).
Open: merge layers
(`input_layers`/`incomings`) have no sample.
