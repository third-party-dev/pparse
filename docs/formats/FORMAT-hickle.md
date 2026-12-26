# FORMAT: hickle

Status: tensors   Updated: 2026-12-16
Blocked: none for the HDF5-backed convention view.
Producer(s): `hickle` Python library (v2.x/3.x legacy layout; v4.x and v5.x current layout; master is 5.0.4)   Extensions: `.hkl`, `.h5` (the extension is not discriminating, see Identification)   Backlog: TASK-39

Resolution of the task name: "hickle" is the PyPI/GitHub library `telegraphic/hickle`, a
pickle-like `dump`/`load` API that writes Python objects into an ordinary HDF5 file via h5py.
It has no binary layout of its own: every byte is HDF5. What makes a file "hickle" is a
set of conventions on top of HDF5: root attributes (`CLASS`/`VERSION` in v3,
`HICKLE_VERSION` in v4+), a `data` node holding the object tree, per-node `type` (and in
v4+ `base_type`) attributes, and in v4+ a `hickle_types_table` group of pickled type
references. The task text and `ident/extensions.py` are right about the HDF5 base but say
nothing of the version split, and the `.h5` extension is shared with Keras, Caffe, etc.

**Judgement (rule 7): not an AI artifact format worth its own parser.** It is a thin
Python-object serialisation convention over HDF5, used for arbitrary Python data (the only
AI-ish Netron sample is a GoogLeNet weight dict). Value comes from the HDF5 layer
(TASK-18.1), which Keras `.h5`, Caffe HDF5 snapshots, and others also need. Recommended plan:
no stand-alone parser; after the HDF5 container parser exists, add a small *view* over it
that recognises hickle roots and exposes `ndarray` datasets as tensors (about the same
amount of work as Netron's 170-line reader). Pickle-fallback datasets must be reported as
opaque/pickle regions and never unpickled by default (see Provenance/safety).

Priority note: Phase A: status=identified schema=none netron=yes samples=public blockers=container:HDF5 family=none(HDF5 container + Python object convention) effort=S

## Sources
Access date for all: 2026-12-04. Upstream raw base: `https://raw.githubusercontent.com/telegraphic/hickle/master/` (commit not recorded; files fetched from `master`, `__version__ = '5.0.4'` at `hickle/__version__.py:15`). Line numbers refer to those fetched copies. Upstream license: MIT-style permissive text, "Copyright (c) 2014 Danny Price and contributors" (`LICENSE:1-8`; the GitHub license API was rate-limited, SPDX id not confirmed).

| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| Netron `source/hickle.js` (local checkout dd82f5d) | RE reader | Match: HDF5 file whose root `CLASS` attribute equals `hickle` (hickle.js:6-12). Walks groups by the `type` attribute: `hickle`/`dict_item` (single child, recurse), `dict`, `ndarray`; anything else throws (hickle.js:32-63). Expects a flat dict of `name -> ndarray` (shape, dtype, endianness, data) and groups by dotted-name prefix into "Weights" nodes (hickle.js:66-78, 102-115). No graph. | MIT. Targets the v3-style layout only (see Versions). |
| Netron `source/hdf5.js` | RE reader, "Experimental HDF5 reader" (hdf5.js:2) | Signature check `\x89HDF\r\n\x1A\n` (hdf5.js:13-14); superblock versions 0/1 parsed (hdf5.js:29-55). The HDF5 layer under hickle. | MIT. Rejects non-zero base address (hdf5.js:51-53). |
| Netron `source/keras.js:9-20` | RE reader | Any HDF5 file whose `CLASS` attribute is *not* `hickle` is claimed as Keras `.h5` (keras.js:14). | Consequence: a v4+ hickle file (no `CLASS`, see below) is mis-claimed as Keras by Netron. |
| Netron `test/models.json:2412-2418` | pointer | One public sample `googlenet.h5`, format "Hickle Weights", issue https://github.com/lutzroeder/netron/issues/998 | MIT |
| Upstream `README.md` (via fetch summary, unconfirmed details) | Official | Purpose; h5py + HDF5 + numpy required; optional `dill` for loading v3/v4 files with v5+; pickle fallback for unknown classes stored "as a dataset". Does not describe the file layout. | |
| Upstream `hickle/hickle.py` | Official | Writer: root attrs `HICKLE_VERSION`, `HICKLE_PYTHON_VERSION` (233-234), object under `data` (238). Reader: v3 attr check `CLASS`/`VERSION`/`PYTHON_VERSION` (353-366) dispatches to `legacy_v3`; v4 attr check (354, 388); 4.0.x vs 4.1+ branches (389-404); `safe=True` default (265, 321-342). | |
| Upstream `hickle/lookup.py` | Official | `hickle_types_table` group of pickled type entries (524-537, 640-681), `type` attribute = HDF5 object reference to a table entry (589, 681), `base_type` attribute on the entry (678, 795), pickle fallback `create_pickled_dataset` with base type `b'pickle'` (1320-1321, 1467-1506), restricted unpickler for `safe=True` (1528-1625), loader option flags read from root attrs (1090-1114). | |
| Upstream `hickle/loaders/load_numpy.py`, `load_builtins.py` | Official | Registered base types: numpy `np_dtype`, `np_scalar`, `ndarray`, `ndarray_masked`, `np_matrix` (load_numpy.py:317-337); `list`, `tuple`, `dict`, `set`, `bytes`, `str`, `int`, `float`, `complex`, `bool`, `None` (load_builtins.py:527-539). ndarray datasets carry attribute `np_dtype` = numpy `dtype.str` as ASCII (load_numpy.py:128, 157, 203). | Dict items are groups of `dict_item` (see lookup.py:1416). |
| Upstream `hickle/legacy_v3/hickle.py` | Official | v3 writer: root attrs `CLASS=b'hickle'`, `VERSION`, `type=[b'hickle']`, `PYTHON_VERSION` (274-280); subgroups `data_<i>` with `type=[<str(type(obj))>]` (351, 370), `dict_item` with `key_type` (377-379), pickle datasets with `type=[b'pickle']` (392-394). Uses `dill` as pickle (53). | |
| HDF5 File Format Specification, https://support.hdfgroup.org/HDF5/doc/H5.format.html | Official (cited by hdf5.js comment) | The underlying container. Not read in this pass; belongs to TASK-18.1. | |

No vendor-confidential material used.

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| v2/v3 "legacy" | hickle <= 3.x (`VERSION` root attribute; reader asserts major 3, `hickle.py:366-376`; legacy loader notes a period where 2.1.0 claims VERSION 3, `legacy_v3/hickle.py:510`, unconfirmed detail) | Root attrs `CLASS=hickle`, `VERSION`, `type`, `PYTHON_VERSION` on the *file root*; children `data_<i>`; `type` is an array of ASCII strings such as `str(type(obj))` (legacy_v3/hickle.py:274-280, 351). | googlenet.h5 (fingerprint check below shows `CLASS`, `VERSION`, `type`, `hickle` strings) |
| v4.0.x | hickle 4.0.* | Root group attrs `HICKLE_VERSION`, `HICKLE_PYTHON_VERSION`; no `CLASS`; object tree under `data` (hickle.py:233-238, 354, 388). Type info "stored directly in h5py attrs" (lookup.py:524-526 comment). | none |
| v4.1+ / v5.x | hickle 4.1.x to 5.0.4 | `type` attr becomes an object reference into `hickle_types_table` (lookup.py:589, 681); `base_type` selects the loader. v5 adds `safe=True` default and restricted unpickler (hickle.py:265, 321-342). | none |

Version split matters for identification: Netron matches only `CLASS == hickle` (v3), so v4+ is invisible to it.

## Samples
| File | sha256 | Size | Version | Source | License | Produced by |
| --- | --- | --- | --- | --- | --- | --- |
| googlenet.h5 | not computed (only head/tail 4 KiB range-read, not stored in PKG) | 24,084,456 bytes (HTTP Content-Length; equals the HDF5 end-of-file address, see Inferences) | v3 layout | https://github.com/vadimkantorov/metriclearningbench/releases/download/data/googlenet.h5 (from Netron test list) | unknown (third-party release asset; do not commit) | unknown, hickle v3-era writer |

Too large for the 5 MB sample budget; only `Range: bytes=0-4095` and the last 4096 bytes were fetched, into the scratchpad. Local producer fixtures are in `tests/data/hickle`. To generate small v4/v5 samples: `pip install hickle` (CPU-only, pulls h5py+numpy), `hickle.dump({'a': np.arange(4, dtype='<f4')}, 'x.hkl')`; also make one with a custom class to produce a pickle-fallback dataset. The experiment is recorded in Byte confirmation.

## Schema and family
- Schema: none (convention in Python source; HDF5 itself is described by the HDF Group spec, see Sources).
- Netron reader: yes (`source/hickle.js`, plus `source/hdf5.js`).
- Family (SKILL §4): no catalog row fits (none: HDF5 container + Python-object convention). Closest existing parser to copy: none for HDF5; for the pickle fallback `lazy/pickle`; for the "view over a container" shape `lazy/pytorch` over `lazy/zip`.

## Identification
- Magic / signature: HDF5 signature `89 48 44 46 0D 0A 1A 0A` at offset 0 (hdf5.js:13-14; observed on the sample, E4 as part of the superblock check below). This identifies HDF5, not hickle.
- Cheap structural checks (<=4 KiB head): HDF5 superblock; then the *root group object header* attributes. v3: attribute names `CLASS`, `VERSION`, `type`, value `hickle` (observed in the sample head at 0x34c, 0x38c, 0x3c8, 0x3f0, E1/E3 below). v4+: root attribute `HICKLE_VERSION` (hickle.py:233, 388) plus a child named `data` and a group `hickle_types_table` (lookup.py:524-530). Attributes can sit in a compact object header (as seen) or be moved to dense storage on big headers (HDF5 detail, unconfirmed for hickle), so a real probe needs the HDF5 parser, not a byte scan.
- Distinguish from: Keras `.h5` (root attrs `keras_version`, `backend`, `model_config`/`layer_names`; unconfirmed here, see FORMAT of Keras when written), Caffe HDF5 snapshots, plain h5py/NetCDF4 files, MATLAB v7.3 `.mat`. The discriminator is the root attribute set, never the extension. `.h5` is also listed under `ident/extensions.py` for keras/tf (`extensions.py:353`) and several pickle-ish entries (631, 643, 711, 765).
- Probe design: Rank.STRUCTURE after HDF5 parsing (root attrs); Rank.EXTENSION only for `.hkl`. Weak signals: `.hkl`, strings `hickle` / `HICKLE_VERSION` in the first 4 KiB.

## File map
not covered in breadth pass (the whole file map is the HDF5 file map; belongs to TASK-18.1). Observed in the fingerprint check only:
| Offset | Length | Name | Type/Encoding | Evidence | Parsed? |
| --- | --- | --- | --- | --- | --- |
| 0x00 | 8 | HDF5 signature | bytes | E4 | no |
| 0x08 | ... | superblock v0, offset size 8, length size 8, end-of-file address at 0x28 | HDF5 | E3 | no |
| 0x88, 0x440 | ... | `TREE` signatures (and `HEAP`, `SNOD`, `GCOL` strings elsewhere in the first 4 KiB), consistent with HDF5 1.x style group B-tree/heap layout | HDF5 | E1 | no |

## Structures
not covered in breadth pass (HDF5 structures: TASK-18.1). Hickle-level conventions per the sources are listed under Versions and Tensors (unconfirmed on bytes except the v3 root attribute names).

## Tensors
- Metadata: each numpy array is an HDF5 dataset; dtype and shape come from the HDF5 datatype and dataspace messages, plus attribute `np_dtype` (numpy `dtype.str`, e.g. `<f4`) in v4+ (load_numpy.py:128, 157, 203; unconfirmed on a sample). Netron reads shape/dtype/endianness from the HDF5 dataset (hickle.js:68). Object arrays or non-HDF5-native dtypes fall back to pickle (lookup.py:1320).
- Data: raw HDF5 dataset storage (contiguous, chunked, optionally filtered with gzip/lzf because hickle passes `compression=` to h5py, README + hickle.py:198 docstring). Offsets/length come from the HDF5 layout message, so tensor data is lazily loadable exactly as far as the HDF5 parser supports chunked + filtered layouts. Both are TASK-18.1 questions.
- dtype mapping: numpy dtype strings map directly onto the registry names (F16/F32/F64/I8.../U8..., bool, complex); no quantised or packed types. Strings and Python objects have no registry dtype (decision-2 friction, minor).
- Tensors are not named by hickle itself: the name is the dict key path (`dict` children of `data`), which Netron splits on `.` (hickle.js:69-71).

## Graph
No graph. Netron only synthesises "Weights" nodes by name prefix (hickle.js:102-115). Not covered otherwise.

## Provenance metadata
Root attributes: `HICKLE_VERSION` (library version string, e.g. `5.0.4`) and `HICKLE_PYTHON_VERSION` (`major.minor.micro`) in v4+ (hickle.py:225-234); `VERSION` and `PYTHON_VERSION` in v3 (legacy_v3/hickle.py:275-280). Loader option flags are stored as extra root attributes (lookup.py:1090-1114). Type references in v4+ are pickled class paths (`pickle.dumps(py_obj_type)`, lookup.py:656); v3 stores `str(type(obj))`, a readable class name.

Safety: pickle fallback datasets and the pickled `type` references can execute code if unpickled. Upstream v5 defaults to `safe=True` with a restricted unpickler (hickle.py:321-342, lookup.py:1528-1625). pparse must never unpickle them; it should expose them as opaque regions annotated `pickle`, optionally walking opcodes with the existing `lazy/pickle` static parser.

## Companion files and dependencies
- Uses the existing HDF5 parser (`lazy/hdf5`, `view/hdf5.py`).
- Needs `pickle` static parsing for fallback objects: `lazy/pickle` exists.
- Optional filters (gzip/zlib via stdlib; LZF has no stdlib engine, would be a codec-layer item, unconfirmed need).

## Schemas
none.

## Inferences
Fingerprint check of googlenet.h5 (first 4096 and last 4096 bytes, via HTTP Range; the tail is float32-looking tensor payload only; there is no footer):
| Claim | Evidence | Level | Counter-evidence checked |
| --- | --- | --- | --- |
| File is HDF5, superblock version 0, 8-byte offsets and lengths | signature at 0x00; byte 0x08 = 0, bytes 0x0d/0x0e = 8/8 (matches hdf5.js:29-45, 13-14) | E3 | none |
| Declared end-of-file address equals the file size | u64 at 0x28 = 0x016f7fe8 = 24,084,456 = HTTP Content-Length | E3 (redundancy) | base address (u64 at 0x18) is 0, as hdf5.js:51-53 requires; free-space address at 0x20 is undefined (all `ff`) |
| Root group object header at 0x320 carries attributes `CLASS`, `VERSION`, `type` and the string `hickle` | name strings at 0x34c, 0x38c, 0x3c8; `hickle` at 0x3f0 (and a second `hickle` at 0x880 in a global heap `GCOL`); matches the v3 writer (legacy_v3/hickle.py:274-286) | E1 (strings and names seen; attribute values not decoded, HDF5 message parsing not done) | no `HICKLE_VERSION`, `data`, or `hickle_types_table` string in the first 4 KiB, consistent with v3 layout but only partial evidence |
So the sample is plausibly a hickle v3-layout file; Status raised to identified on that basis. Strictly this is E1 for the hickle claim.

## Byte confirmation and test vectors

Local CPU producer samples made with Python 3.11.18, NumPy 1.26.4 and
h5py 3.16.0. Generator in `tests/labs/hickle`.

| File | Size | SHA-256 | Expected |
| --- | ---: | --- | --- |
| v3.hkl | 8296 | 204723dc186dc16bd06440ea17dce34408a221f462b32b2d5b7c8f8cd01cb825 | bundled legacy writer 3.4.8, CLASS=hickle, one F32 [2,3] at /data_0/'w'/data_0 |
| v4.hkl | 23016 | cdb8dd0fc235984e4952c6cf46ca83e722d22efa1fe63e9fbe24b6b1f8d5f704 | 4.0.4, direct base_type, three arrays including two F32 big-endian occurrences and one I16, one pickle fallback |
| v5.hkl | 27936 | ab7570aa78ffd02be470443bea86131dcef50124d2a0222b8496d57d077301f0 | 5.0.4, two arrays, one object alias, one pickle fallback, three type table entries |

The HDF5 object and attribute checks agree with independent h5py
addresses and array values (E5). The v5 `type` is a scalar HDF5 object
reference. Its destination under `hickle_types_table` is a dataset whose
`base_type` references the named anchor in the same table. In v5 a dataset
with no `type` is the pickle fallback unless its HDF5 datatype is an object
reference, in which case the scalar stored reference is a memoized alias.
Both variants occur in v5.hkl. V4 instead marks its fallback dataset with
direct `base_type=pickle`. V5 has no CLASS attribute.

Storage spans, gaps and HDF5 metadata remain available via the HDF5 view.
The Hickle view overlays opaque regions for serialized type records and
fallback objects, with physical ranges when HDF5 can locate them. It reports
aliases independently of the target's tensor record.

## Open questions / next session

- The public GoogLeNet asset remains a fingerprint-only check. The
  bundled v3 producer provides deterministic legacy coverage locally.
- Dense attributes, complex arrays and masked arrays depend on the base
  HDF5 reader and the native datatype. The view preserves their layout
  without assigning unsupported NumPy interpretations.

HDF5 located coverage on these fixtures is 8240/8296 (99.3%), 21503/23016 (93.4%), and 26081/27936 (93.4%). The Hickle opaque overlay includes 0, 489, and 163 stored bytes respectively.
