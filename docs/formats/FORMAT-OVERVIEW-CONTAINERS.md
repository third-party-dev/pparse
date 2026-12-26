# pparse containers: order and model choices

Date: 2026-12-07. Container tasks are subtasks of TASK-18 (`pparse cont`).
Format-level view: [FORMAT-IDENT-OVERVIEW.md](FORMAT-IDENT-OVERVIEW.md).

The order and model and effort choices are planning estimates.

| Order | Container | Task | Unblocks | Research and plan | Implement | Notes |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | msgpack | TASK-18.4 | flax | Opus / medium | Sonnet / high | Simple spec; sets the pattern for UBJSON and BSON |
| 2 | UBJSON | TASK-18.10 | xgboost (`.ubj`, `.model`) | Sonnet / medium | Sonnet / medium | Follows the msgpack pattern |
| 3 | BSON | TASK-18.3 | flux | Sonnet / medium | Sonnet / medium | Follows the msgpack pattern |
| 4 | HDF5 | TASK-18.1 | keras, hickle, parts of nnabla and caffe | Opus / high | Opus / medium | Biggest payoff and biggest job; offset-linked structures, several versions |
| Implemented | [protobuf-text](FORMAT-protobuf-text.md) | TASK-18.2 | text forms of Caffe, Caffe2, MediaPipe, NNabla, Paddle, UFF and TensorFlow | Opus / medium | Sonnet / high | Ordered fields and scalar tokens available to schema-aware callers |
| 6 | [tf-table + Snappy](FORMAT-tf-table.md) | yannt-5bv.6 | TensorFlow checkpoints | Opus / medium | Sonnet / high | Footer and handles verified. Compressed blocks need raw Snappy. |
| Later | [tensorstore-ocdbt](FORMAT-tensorstore-ocdbt.md) | yannt-5bv.5 | newer flax checkpoints | Opus / high | Opus / medium | Both public manifests match v0 and CRC32C. Compressed objects need Zstandard integration. |
| Later | [tfrecord](FORMAT-tfrecord.md) | yannt-5bv.7 | tf event files and datasets | Sonnet / medium | Sonnet / medium | Both frame CRCs verified on a public event file. |
| Implemented | [ELF](FORMAT-elf.md) | TASK-18.8 | TVM compiled `.so` | Sonnet / medium | Sonnet / medium | ELF32 and ELF64, section and symbol ranges, including shared objects with stripped section headers |
| Later | [Java serialization](FORMAT-java-serialization.md) | yannt-5bv.9 | weka | Opus / high | Opus / medium | JDK fixture header verified. Weka class data and custom object boundaries remain open. |

Models are Opus 5.5 and Sonnet 5.5. After each implementation phase, run `/code-review` on Opus, mainly to
check hostile-input handling and resume of truncated files.
