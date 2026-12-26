# FORMAT: sklearn

Status: tensors   Updated: 2026-12-23
(tensors = arrays checked against scikit-learn 1.10.0 itself, see Implementation; older releases unchecked)
Blocked: none for joblib since 2026-12-10 (TASK-101: `lazy/pickle` reads joblib inline arrays, option `joblib`, default on; compressed joblib files go through the zlib/gzip/bzip2/xz/lzma-alone/lz4 container parsers; see FORMAT-joblib.md). Was: needs a joblib-aware step in front of `lazy/pickle` for `.joblib` files (see Companion files); no `pparse-cont:` task exists for joblib yet
Producer(s): scikit-learn estimators saved with `pickle.dump` or `joblib.dump`; the same module in Netron also takes scipy objects, hmmlearn models and the `sklearn`-API wrappers of xgboost and lightgbm        Extensions: `.pkl`, `.pickle`, `.joblib`, `.model`, `.meta`, `.pb`, `.pt`, `.h5`, `.pkl.z`, `.joblib.z`, `.pickle.dat`, `.bin` (Netron's registration; only `.pkl`/`.pickle`/`.joblib` are conventional)        Backlog: TASK-96

Resolution: scikit-learn has **no file format of its own**. A saved model is a Python pickle (or a joblib
file, which is a pickle plus inline raw ndarray data and optional whole-file compression) of an estimator
object. "Format" here means: a pickle whose top-level object, list, or dict of objects has classes under
`sklearn.`, `scipy.`, `hmmlearn.` (and `xgboost.sklearn.`, `lightgbm.sklearn.`). The container work is the
existing `lazy/pickle` plus joblib; the format work is **recognising and presenting the estimator**. It is
covered by no other task (FORMAT-numpy.md flagged joblib as a sibling without a task; TASK-43 lightgbm and
TASK-71 xgboost overlap only for their sklearn-API wrappers). `ident/extensions.py` has an entry (l.710-722)
and nothing more. Found missing by the Netron gap list (TASK-81).

Priority note: Phase A: status=researched schema=none netron=yes samples=none blockers=container:joblib family=pickle-based (pytorch legacy pickles, `lazy/pickle`) effort=M

## Sources
| Source | Kind (official / RE / folklore) | Covers | Notes |
| --- | --- | --- | --- |
| Netron `source/sklearn.js` (291 lines), `source/sklearn-metadata.json` (local checkout 280e6cc7, accessed 2026-12-09) | RE (third-party reader) | detection (`sklearn.js:8-39`): unpickle, then the object's `__class__.__module__ + '.' + __name__` must start with `sklearn.`, `xgboost.sklearn.`, `lightgbm.sklearn.`, `scipy.` or `hmmlearn.`; or a list whose items all do; or a dict/Map whose values all do. Display: `_sklearn_version` attribute becomes the version in the format name (l.62-97); one module per list item or dict key | MIT. Registered at `view.js:7296` (README: "scikit-learn", experimental; the module itself starts `// Experimental`). `sklearn-metadata.json` holds per-class documentation (attribute names) |
| https://raw.githubusercontent.com/scikit-learn/scikit-learn/main/sklearn/base.py (accessed 2026-12-09), `BaseEstimator.__getstate__` (l.499-517) | official | the state dict gains `_sklearn_version` (the writer's version) when pickling; `__setstate__` (l.521-) warns on a version mismatch (`pickle_version = state.pop("_sklearn_version", "pre-0.18")`) | scikit-learn is BSD-3-Clause (not re-checked via API) |
| https://raw.githubusercontent.com/joblib/joblib/main/joblib/numpy_pickle.py, `compressor.py` (accessed 2026-12-09; also read for FORMAT-numpy.md) | official | joblib layout: `NumpyArrayWrapper` (l.64-), array bytes written inline after the pickled wrapper, 16-byte alignment (`NUMPY_ARRAY_ALIGNMENT_BYTES`, see FORMAT-numpy.md), whole-file compression prefixes `ZF` (legacy), `78` zlib, `1f 8b` gzip, `BZ` bz2, `fd 37 7a 58 5a` xz, `5d 00` lzma, `04 22 4d 18` lz4 (`compressor.py` l.38-44) | BSD-3-Clause |
| FORMAT-numpy.md (this repo), l.9-10, 28, 151, 177 | internal | the same joblib facts, the observation that the pickle parser would read inline array bytes as opcodes, and that no task covers joblib | |
| FORMAT-pytorch.md, `lazy/pickle/design.md` | internal | the static pickle approach (GLOBAL/REDUCE/BUILD nodes, nothing executed) | not re-read in this pass |

Netron reader: yes (`source/sklearn.js`). Note that Netron interprets the pickle with its own sandboxed Python-object model; pparse must remain static (§9: never `pickle.load`).

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| pickle protocol 0-5 (`lazy/pickle` handles the protocols, per its design doc; not re-checked) | any Python | the stream version | none |
| joblib: `ZF`-prefixed legacy (before 0.9.3), joblib <= 1.1 (no alignment padding), joblib >= 1.2 (16-byte aligned arrays) | per FORMAT-numpy.md | see there | none |
| scikit-learn estimator state | `_sklearn_version` in the state dict (e.g. "1.5.2"); absent in files older than 0.18 | attribute names and nested objects change between scikit-learn releases (not catalogued) | none |

## Samples
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| none local; none located | | | | | | |

Generate tiny ones outside pparse with a CPU Python environment: `joblib.dump(LogisticRegression().fit(X, y), "lr.joblib")`, `pickle.dump(..., open("lr.pkl", "wb"), protocol=4)`, `compress=3` for a zlib `.z`-style file, plus a `DecisionTreeClassifier`, a `Pipeline`, a `scipy.sparse.csr_matrix`, and an `hmmlearn.hmm.GaussianHMM`. The producing library gives an oracle (`get_params()`, `coef_`, attribute names). pparse must never import scikit-learn.

## Schema and family
- Schema: none. The "schema" is the Python class layout of each estimator at the writing version (scikit-learn source is the reference; Netron's `sklearn-metadata.json` is a derived index of class and attribute names, MIT).
- Netron reader: yes.
- Family (§4): zip/pickle family without the zip: pickle object stream. Parser to copy: `lazy/pickle` (+ `lazy/pytorch` for how a pickle becomes a module tree with parameters).

## Identification
- Magic / signature: none specific to scikit-learn. Pickle itself: protocol 2+ starts `80 <proto>`; protocol 0/1 text-ish (`(`, `c`, ...); protocol 4+ typically `80 04 95 <u64 frame length>`. joblib: a pickle (same start) or one of the compressor prefixes above.
- What identifies the *format*: a `GLOBAL`/`STACK_GLOBAL` for a class in `sklearn.*` (with `xgboost.sklearn`, `lightgbm.sklearn`, `scipy.*`, `hmmlearn.*`) as the class of the top-level object, found by walking the opcodes statically (the class name strings sit in the first kilobytes for small estimators; a fitted tree ensemble may place the top-level `GLOBAL` early, as the object is created before its state). A `_sklearn_version` key string in the stream is a strong secondary signal.
- Distinguish from: other pickle-based formats claiming the same extensions (`lasagne`, `lightgbm` `.pkl`/`.model`, `numpy`, `hickle`, PyTorch legacy `.pt`/`.pkl`): by the top-level class's module. The `.pb`, `.h5`, `.pt`, `.bin` extensions come from Netron's list and make no sense as conventions here: treat as weak signals only.
- Probe design: Rank.MAGIC for pickle (or joblib) plus an `sklearn.`-family class at the root; the pickle parser's own probe stays the generic fallback; `Match.supersedes` the generic pickle parser the way pytorch supersedes zip.

## File map
Not sourced. Layout is whatever the pickler wrote: pickle opcode stream (framed in protocol 4+), with for joblib the inline array bytes between opcodes. A static walk gives nodes per opcode; the estimator structure is the REDUCE/BUILD tree.

## Structures
- Pickle level: opcode stream parsed by `lazy/pickle`.
- Estimator level (to be catalogued in Phase B from Netron's metadata and from samples): a `BaseEstimator` is a class reference + a state dict (`__dict__`) of hyper-parameters (constructor arguments), fitted attributes (names ending in `_`), and `_sklearn_version`. Containers: `Pipeline.steps` (list of (name, estimator)), `ColumnTransformer.transformers`, ensembles (`estimators_`), trees (a `Tree` extension object with its own state tuple).
- NumPy arrays: via `numpy.core.multiarray._reconstruct` + `BUILD` (shape, dtype, order, raw bytes) in plain pickles, via `NumpyArrayWrapper` plus inline bytes in joblib (FORMAT-numpy.md).

## Tensors
Fitted attributes that are ndarrays are the "tensors" (`coef_`, `intercept_`, `feature_importances_`, tree node arrays, ...): name = attribute path, dtype/shape from the pickled `numpy.dtype` and shape tuple, data = bytes in the pickle (protocol 5 out-of-band buffers are not in a single file) or joblib's inline region. dtype registry mapping (decision-2) from NumPy dtype strings (`<f8`, `<i8`, ...); structured dtypes (tree node arrays) have fields: needs a per-field entry.

## Graph
There is no operator graph. The structure is the estimator composition (Pipeline steps, ensembles, `ColumnTransformer`). Netron shows one node per estimator with its attributes; for pparse a module tree (as `lazy/pytorch` does with `_modules`) is the closest equivalent, derived through the shared Graph view (decision-3) only for Pipeline-like composition.

## Provenance metadata
`_sklearn_version`; class path of every estimator (`sklearn.linear_model._logistic.LogisticRegression`: the private module path reveals the writing era); joblib compressor prefix; Python pickle protocol.

## Companion files and dependencies
- **joblib** (needed for `.joblib`, `.z`, and joblib-written `.pkl`): the pickle parser would misread inline array bytes as opcodes. Needs a joblib-aware step before sklearn can be covered (first: recognise the joblib wrapper classes and skip `len = prod(shape) * itemsize` bytes plus the alignment pad; compressed files go through the codec layer (zlib, gzip, bz2, xz, lzma exist in stdlib; lz4 needs a library: optional, report unsupported when absent, §1.5)). Per the skill, a `pparse-cont: joblib` task is the standard way to track this; **none was created in this Phase A pass** (the user's instructions limited this pass to research and FORMAT files); recommend creating it.
- Overlap: TASK-54 (numpy) sees ndarrays inside pickles; TASK-43/TASK-71 (lightgbm, xgboost) for their sklearn-wrapper pickles; TASK-97 (lasagne) shares the extensions and the joblib dependency; TASK-80 (pytorch) shares the pickle parser.
- Security: never execute pickled code; class references are data.

## Schemas
None. Possibly a table `data/sklearn/classes.json` derived from Netron's `sklearn-metadata.json` (MIT, attribute names per class), decided in the plan.

## Inferences
| Claim | Evidence | Counter-evidence checked |
| --- | --- | --- |
| A scikit-learn model is recognised by the module path of the root object's class, plus `_sklearn_version` in its state. | E1: Netron's detection code and scikit-learn's `__getstate__`; no pickle was read. | none (no sample) |
| `.pb`/`.h5`/`.pt`/`.bin` are not real scikit-learn extensions. | E0: reasoned from the formats those extensions belong to; the Netron list is the only source | none |

## Open questions / next session
- Build small samples (see Samples) and check where the root `GLOBAL` sits in the stream and how `_sklearn_version` appears; measure how often it is within the first 4 KiB.
- Run the existing pickle parser over them: does it survive joblib files, protocol 5, and large tree ensembles? What does it do with the raw array bytes?
- Create (after user approval) `pparse-cont: joblib` and decide whether sklearn should depend on it as a phase.
- Catalogue the estimator classes worth special treatment (linear models, trees/ensembles, Pipeline, preprocessing scalers, SVM, KNN) and the attribute lists from `sklearn-metadata.json`.
- Compatibility across scikit-learn releases for the Tree extension type's state tuple.
- scipy and hmmlearn objects: which classes (sparse matrices, `scipy.stats` frozen distributions, `hmmlearn.hmm.*`) are in scope?

## Test vectors
Files written by scikit-learn 1.10.0: a Pipeline (pickle protocols 2 and 4, joblib) and a RandomForest
(protocol 5). No sample from an older release, scipy or hmmlearn.

## Implementation (2026-12-22)

Code: `lazy/sklearn/`, `view/sklearn.py`; CLI `pparse sklearn view`.

- Identification: the first class the pickle names (opcode walk, nothing executed) is under `sklearn`, `scipy`,
  `hmmlearn`, `xgboost.sklearn` or `lightgbm.sklearn`; supersedes the generic pickle parser.
- Verified against scikit-learn 1.10.0 itself (Pipeline: pickle protocols 2 and 4, joblib; RandomForest:
  protocol 5): array bytes and shapes match.
- Views: estimators with hyper-parameters and fitted attribute names; arrays as tensors (including protocol 5
  `_frombuffer`); Pipeline step edges. Structured arrays (tree node tables) are located, fields not mapped.
- Not checked: old scikit-learn releases, hmmlearn and scipy objects (probe only). A dict or list root whose
  first class is not in these families is left to the pickle parser.
- joblib arrays rely on yannt-cvh (closed 2026-12-23).
