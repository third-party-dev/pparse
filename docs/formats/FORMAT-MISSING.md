# Formats Netron reads that pparse neither supports nor plans

Compared on 2026-12-08 against **Netron 9.3.9**, commit `ead7a9a1d547d2b085d0ead771880bf7a327a909`
(2026-12-07, https://github.com/lutzroeder/netron), using its `README.md` and the format modules registered in
`source/view.js` (lines 7279-7348). Backlog: TASK-81, which holds the full classification of all 72 Netron
entries (one line each, with the name mapping).

How a format was classified:
- **supported**: pparse has a parser (`src/thirdparty/pparse/lazy/<name>/`, or a view over the generic
  flatbuffers parser with a shipped schema: tflite, mnn, rknn);
- **planned**: a `FORMAT-<name>.md` exists here, or a Backlog task exists for the format;
- **missing**: neither. Only these are listed below.

A format that an existing document only names in passing (as a sibling without a task) counts as missing; the
last column says where it is named. Nothing here was researched beyond what Netron's module shows: layout,
schema and samples are Phase A work (`docs/plans/SKILL-ai-artifact-parser.md`), done per format later. No
Backlog tasks were created for these.

## Missing model formats (9)

"Netron status" is what the README says (it lists formats as supported or experimental); a format the README
does not list is marked "source only", with "experimental" added when the module starts with an
`// Experimental` comment.

| Format | Extensions (Netron) | Netron status | Netron module | What it is | Named in pparse docs |
| --- | --- | --- | --- | --- | --- |
| MindSpore MindIR | `.mindir` | source only | `mindir.js`, `mindir-proto.js` | MindSpore's protobuf model format (`mind_ir.ModelProto`); not the FlatBuffers `.ms` of MindSpore Lite | FORMAT-mslite.md, FORMAT-tflite.md, REPORT.md (sibling, no task) |
| TOSA | `.tosa`, `.json` | source only | `tosa.js`, `tosa-schema.js` | Arm's Tensor Operator Set Architecture graph as FlatBuffers (file identifier `TOSA`), or its JSON rendering | FORMAT-mlir.md, FORMAT-tflite.md, REPORT.md (sibling, no task) |
| LiteRT-LM | `.litertlm` | source only | `litertlm.js`, `litertlm-schema.js`, `litertlm-proto.js` | Google's on-device LLM bundle: magic `LITERTLM`, version, then FlatBuffers metadata describing sections | FORMAT-mediapipe.md, FORMAT-tflite.md, REPORT.md (sibling, no task) |
| JAX Export | `.jax`, `.jax_export`, `.jax_exported` | README: experimental ("JAX") | `jax.js`, `jax-schema.js` | `jax.export` serialization: FlatBuffers `Exported` holding an MLIR bytecode module | FORMAT-flax.md ("not to be confused with") |
| scikit-learn | `.pkl`, `.pickle`, `.joblib`, `.model`, `.meta`, `.pb`, `.pt`, `.h5`, `.pkl.z`, `.joblib.z`, `.pickle.dat`, `.bin` | README: experimental; module marked experimental | `sklearn.js`, `sklearn-metadata.json` | pickle or joblib files whose objects are `sklearn.*` estimators (the same module also takes `scipy.*` and `hmmlearn.*` objects) | ident entry only; joblib is named in FORMAT-numpy.md |
| Lasagne | `.pkl`, `.pickle`, `.joblib`, `.model`, `.pkl.z`, `.joblib.z` | source only, experimental | `lasagne.js`, `lasagne-metadata.json` | pickle of a `nolearn.lasagne.base.NeuralNet` object | ident entry only |
| ESP-DL | `.espdl` | source only | `espdl.js`, `espdl-schema.js` | Espressif's model format for ESP32 chips: magic `EDL2`, 16-byte header, then FlatBuffers `espdl.Model` | not named |
| SnapML | `.dnn` | source only, experimental | `dnn.js`, `dnn-proto.js` | Snap's Lens Studio model, a protobuf `dnn.Model` | not named |
| IMGDNN | `.dnn`, `params`, `.json` | source only | `imgdnn.js` | Imagination Technologies NNA compiled model, magic `IMGDNN`. Netron only recognises it and reports "undocumented IMGDNN data" | commented-out ident entry only |

## Missing generic containers (0)

Netron's container readers were checked against the pparse container parsers and the `pparse-cont` tasks
(TASK-18.x). The one missing container, FlexBuffers (`custom_options` of TFLite and Circle operators), has a
parser since TASK-18.12 (`lazy/flexbuffers`, [FORMAT-flexbuffers.md](FORMAT-flexbuffers.md)).

Containers that are covered, for the record: zip, tar, gzip, JSON, XML, pickle, HDF5, protobuf binary,
FlatBuffers, FlexBuffers, BSON, MessagePack and UBJSON have parsers; NumPy `.npy`/`.npz` is planned (TASK-54), protobuf text
is TASK-18.2, TFRecord (event files) TASK-18.7, the TensorFlow checkpoint table TASK-18.6. Netron's `python.js`
(it interprets Python source and pickled objects) and `text.js` (line reader) are helpers, not containers.

## Not gaps

- Netron message (`.message`, `.netron`, `.maxviz`; `message.js`): a JSON graph interchange (`{"signature": "netron:..."}`) that
  other tools write so Netron can draw their graphs. Not a model format, and plain JSON that the JSON parser
  already reads. Judged not worth a task (user, 2026-12-09).
- Different names for the same format (TensorFlow Lite / tflite, Core ML / coreml, Arm NN / armnn, MindSpore
  Lite / mslite, Torch7 / torch, DaVinci OM / om, and so on) are matched in the classification on TASK-81.
- Sub-formats that one Netron module reads and one pparse document already covers: torch.export, TorchScript
  and legacy pickles (pytorch); ONNX Runtime `.ort`, ONNX text and JSON (onnx); TensorFlow.js, SavedModel,
  MetaGraph, event files, fingerprint (tf, keras); Paddle Lite `.nb` and PIR JSON (paddle); pnnx (ncnn);
  `.mlpackage` / `.mlmodelc` / MIL (coreml, espresso); Hailo `.har` (hailo); DaVinci `PICO` (om, cambricon).
- `.cambricon`, `.vnnmodel` and `.nnc` are only recognised by Netron (no reader); pparse plans all three
  (TASK-25, TASK-69, TASK-52).
