# FORMAT: TFRecord

Status: complete | Updated: 2026-12-13  
Blocked: none for documented framing.  
Producers: TensorFlow CPU 2.22.0 `tf.io.TFRecordWriter` and TensorBoard event writers (public sample release unknown). Extensions and names: `.tfrecord`, `.tfrecords`, `.tfrec`, `events.out.tfevents.*`, arbitrary. Beads: `yannt-5bv.7`.

## Sources

Accessed 2026-12-13.

| Source | Kind | Scope and license |
| --- | --- | --- |
| [TFRecord tutorial](https://www.tensorflow.org/tutorials/load_data/tfrecord) and [TFRecordOptions](https://www.tensorflow.org/api_docs/python/tf/io/TFRecordOptions) | Official | Record envelope, producer API and GZIP/ZLIB options. Documentation CC-BY-4.0, sample code Apache-2.0. |
| [XLA/TSL record writer](https://raw.githubusercontent.com/openxla/xla/main/xla/tsl/lib/io/record_writer.cc) and [CRC32C helpers](https://raw.githubusercontent.com/openxla/xla/main/xla/tsl/lib/hash/crc32c.h) | Official implementation | [Record reader](https://raw.githubusercontent.com/openxla/xla/main/xla/tsl/lib/io/record_reader.cc), little-endian header/trailer, masking and compressed reader behavior. Apache-2.0. |
| [TensorBoard record writer](https://raw.githubusercontent.com/tensorflow/tensorboard/master/tensorboard/summary/writer/record_writer.py), [Event proto](https://raw.githubusercontent.com/tensorflow/tensorboard/master/tensorboard/compat/proto/event.proto), [TensorFlow Example proto](https://raw.githubusercontent.com/tensorflow/tensorflow/v2.20.0/tensorflow/core/example/example.proto) | Official | Independent frame writer and examples of typed payloads. Apache-2.0. |
| [Netron tf.js](https://raw.githubusercontent.com/lutzroeder/netron/main/source/tf.js) and [tf-proto.js](https://github.com/lutzroeder/netron/blob/main/source/tf-proto.js) | Third-party implementation | `EventFileReader` applies the length CRC check to TensorBoard event filenames. The generated schema covers TF payloads. Netron does not offer a generic TFRecord dataset reader. MIT. |

## Versions

| Layer | Version or variant | Evidence |
| --- | --- | --- |
| TFRecord | Unversioned sequence. No global header, record count, footer or index. | E4–E5, published layout and complete raw sample maps |
| TensorBoard Event | `brain.Event:1` and `brain.Event:2` in Event field 3. Both use the same envelope. | E5, a V1 marker emitted with the current writer, a generated V2 graph fixture, and a public V2 event. No historical V1 producer was sampled. |
| Stream transport | Raw bytes, GZIP or ZLIB around the entire stream. | E5, CPU writer/reader and independent stdlib decompression gave identical logical bytes. |

## Samples

See the [research lab](../../tests/labs/tfrecord/README.md) for the exact command
and [observations](../../tests/labs/tfrecord/observations.json) for all SHA-256
digests and checksums. The generated fixtures use synthetic inputs and
`tensorflow-cpu==2.22.0`. Bytes for the [public Sea-Wave event](https://github.com/LiuyinYang1101/Sea-Wave/blob/main/train/exp/EEGWaveRegressor_population_ch32_layer20/logs/tensorboard/events.out.tfevents.1691397043.LAPTOP-O2VBGHVL.56284.0)
remain outside the repository. The source repository is MIT.

| Specimen | Physical bytes | Payloads |
| --- | ---: | --- |
| `examples.tfrecord`, `.gz`, `.zlib` | 63 / 71 / 59 | Same two `Example` messages, with int64 feature `id` values 7 and 128 |
| `opaque.tfrecord` | 37 | Zero-length record, then five bytes `ff 00 72 61 77` |
| `large.tfrecord` | 8,228 | One 8,192-byte opaque payload, then four bytes |
| `empty.tfrecord` | 0 | Zero records |
| `legacy.tfevents` | 31 | Synthetic Event V1 marker |
| `events.out.tfevents.research` | 323 | Event V2 marker and source metadata, GraphDef, MetaGraphDef |
| Public `tfevents` | 40 | Event V2 marker, SHA-256 `dca19a7077b07a8553bbe8e07b4e7b27e7439090834858f102c7ccad1bfb163c` |

## Schema and family

The container has a published binary layout. The official Apache-2.0
`Event`, `Example` and `SequenceExample` protobuf schemas can be shipped as data
for typed payload adapters. No new parser schemas ship with this research.
The closest family is “Compressed/archived wrapper.” Use `lazy/tar` for the
sequential walk, `lazy/gzip` or `lazy/zlib` for the outer stream, and
`lazy/protobuf` for bounded typed children. Netron's Event reader
uses the masked length CRC with a TensorBoard filename and handles graph
fields. Its reader targets events.

## Identification

- Use a maximum 4 KiB head window for the probe. No fixed magic. Check the
  CRC of the first eight bytes, then validate the first record's extent
  using the known size when available. This supports `Rank.STRUCTURE` for a
  complete first frame. If the first payload and trailer lie in the head,
  require the payload CRC too. A subsequent complete header inside the window
  supplies additional evidence. Verify all frame CRCs within the parser's own
  bounded validation policy (E3–E5).
- A trusted first header whose body extends past known EOF supports a possible
  truncated file. Keep that weaker than a complete structural match.
  Use `.tfrecord`, `.tfrecords`, `.tfrec` and the
  `events.out.tfevents.*` name as weak signals. An empty stream has no byte
  signature. Raw protobuf and other length-prefixed streams can share lengths
  or extensions. The length CRC supplies the discriminator (E3–E5).
- Use the GZIP/ZLIB parser to expose the decompressed stream and probe that
  extraction. The wrapper header alone identifies the compression format.
  No tail window is needed for raw TFRecord (E4–E5).

## Structures

For a frame starting at logical offset `r`, let `n` be the payload length.
All integer fields are unsigned little-endian. The next frame starts at
`r + n + 16`. There is no alignment padding (E4–E5).

| Relative offset | Width | Field | Interpretation | Evidence |
| --- | ---: | --- | --- | --- |
| 0 | 8 | length | Payload byte count `n` | E4–E5 |
| 8 | 4 | masked_length_crc | CRC32C of the eight stored length bytes, masked | E3–E5 |
| 12 | `n` | payload | Bounded opaque bytes by default. Zero bytes are legal. | E4–E5 |
| `12 + n` | 4 | masked_payload_crc | CRC32C of payload only, masked | E3–E5 |

CRC32C uses the Castagnoli polynomial (reflected `0x82f63b78`, initial and final
XOR `0xffffffff`). The mask is rotate-right-15 and add `0xa282ead8` modulo
2³². The unmasked CRC32C of `123456789` is `0xe3069283`. The masked CRC32C
of the empty payload is `0xa282ead8` (E3–E5).

## File map and test vectors

All ranges are zero-based and half-open. Each row's first 12 bytes and last
four bytes are the framing fields above. Payloads account for the remaining
bytes. Framing coverage counts the 16 interpreted bytes per record and
byte accounting includes the bounded payloads. All complete specimens map
100% of their bytes. The empty stream has no spans (E4).

| Logical stream | Frame span | Payload span | Length / payload CRC | Framing coverage |
| --- | --- | --- | --- | --- |
| Examples (raw or decompressed) | `[0,31)` | `[12,27)` | `092b536d / 171218fc` | 32/63 total |
| Examples | `[31,63)` | `[43,59)` | `18fefb95 / de2bd3b5` | |
| Opaque | `[0,16)` | `[12,12)` | `07980329 / a282ead8` | 32/37 total |
| Opaque | `[16,37)` | `[28,33)` | `3e04b2ea / 251a800d` | |
| Large | `[0,8208)` | `[12,8204)` | `04f24dbe / 913739b9` | 32/8228 total |
| Large | `[8208,8228)` | `[8220,8224)` | `04524542 / 73fa0901` | |
| V1 Event marker | `[0,31)` | `[12,27)` | `092b536d / 03a9735d` | 16/31 |
| V2 Event graph stream | `[0,61)` | `[12,57)` | `fb8a413c / 0c457ab4` | 48/323 total |
| V2 Event graph stream | `[61,191)` | `[73,187)` | `823a0525 / 339e4e6d` | |
| V2 Event graph stream | `[191,323)` | `[203,319)` | `d273675f / 47458ed9` | |
| Public V2 Event | `[0,40)` | `[12,36)` | `224b7fa3 / 74bf2ef0` | 16/40 |

| Physical wrapper | Header | Compressed DEFLATE data | Trailer |
| --- | --- | --- | --- |
| GZIP, 71 bytes | `[0,10)`, starts `1f 8b 08 00` | `[10,63)` | `[63,71)`, CRC32 `0x4c188e51`, decoded size 63 |
| ZLIB, 59 bytes | `[0,2)`, `78 9c` | `[2,55)` | `[55,59)`, Adler-32 `0xf6860a9d` |

Both wrappers decode to the exact 63-byte raw stream (E4–E5). The wrapper
checksums and logical TFRecord CRC32Cs apply to different ranges.

## Tensors, graph and provenance

TFRecord supplies no tensor table or graph at the container layer. Dataset
records only have typed fields under an explicit dataset schema. Protobuf wire
validity alone is ambiguous because arbitrary byte strings can be records.

The generated Event stream maps two bounded graph children. In record 1
(zero-based), Event field 4 is a wire-type 2 field with value at `[86,187)` in
the stream, or `[13,114)` relative to the Event. In record 2, Event field 9
has its value at `[216,319)`, or `[13,116)` relative to the Event.
Use those field payloads as GraphDef and MetaGraphDef extractions. GraphDef
node 0 is `input` (`Const`), node 1 is `output` (`Identity`), with ordered
input `input`. The MetaGraphDef contains the same GraphDef. Its constant is
an attribute of the embedded graph. Tensor extraction and graph projection
belong to the TensorFlow adapter (E5).

Event field 1 stores `wall_time` as a fixed64 double and field 2 stores
`step` as a varint. The fixture's first Event stores `brain.Event:2` in
field 3, value `[23,36)`, and `source_metadata.writer` in field 10,
nested string value `[40,57)` (`tfrecord-research`). The file version
marker identifies the Event payload format. Producer version, paths and
timestamps should only be surfaced when present in their own metadata (E5).

## Companion files and dependencies

No companion files. Compressed streams use the existing GZIP or ZLIB
extraction design. Selected Event child schemas and graph projection are
tracked with [TensorFlow](FORMAT-tf.md) (`yannt-bgf`). [TF table](FORMAT-tf-table.md)
and [OCDBT](FORMAT-tensorstore-ocdbt.md) also use CRC32C. They have their own
checksum scopes.

## Inferences and failure cases

| Experiment | Result | Evidence |
| --- | --- | --- |
| Independently walk and checksum raw and decompressed streams | Frame spans tile each stream. Payload lists match TensorFlow's reader. | E3–E5 |
| Flip first length CRC, first payload byte, or first payload CRC | `DataLossError`, zero records returned. | E3, mutation and oracle |
| Cut the second frame within its 12-byte header at stream offset 40 | TensorFlow's compatibility iterator returns one record and EOF. Nine trailing header bytes remain. | E4–E5, extent and oracle |
| Cut the second payload at 44 or trailer at 62 | One complete record, then `DataLossError`. | E4–E5, extent and oracle |
| Cut at 31, on a record boundary | One complete record and ordinary EOF. No total count or footer indicates a missing record. | E4–E5 |
| Parse opaque, empty-record and zero-record streams | Valid container inputs. Payload schema and record count are independent of filename. | E4–E5 |

For pparse, preserve truncated bytes and distinguish a partial header from
clean EOF. Treat a failed length CRC as an untrusted boundary and retain the
rest as an opaque suffix. A valid header with a checked extent allows a
corrupt payload to stay bounded, with its checksum diagnostic attached. The
next header can then be validated independently. This continuation policy is
a proposed parser behavior. The TensorFlow oracle stops on the first
checksum error.

## Open questions

XLA has a source-level Snappy stream option. No Snappy stream or framing
interoperability was sampled. It remains outside the supported wrapper plan.
No historical V1 TensorBoard writer output was checked. The legacy marker
test covers message and envelope compatibility. Unknown or unselected record
schemas stay opaque even though all envelope bytes are accounted for.

## Parser behavior

`pparse tfrecord view PATH` exposes the logical record map. Use
`obj.payload(i)` to open an independent, bounded reader and
`obj.protobuf(i, pb_path=..., message_type=...)` to apply a descriptor
explicitly. The scanner unwraps GZIP and ZLIB before identifying TFRecord.
A checksum-verified first Event with a known marker enables Event provenance
and discovery of bounded GraphDef and MetaGraphDef children. Their model
semantics belong to a TensorFlow reader.

The parser checks payload CRC32C within a configurable aggregate byte budget
of 16 MiB by default. It also verifies the first record if it fits the 4 KiB
probe window. Larger payloads whose checksum is deferred remain accessible as
ranges. Record declarations above the configurable size limit (1 GiB by
default) leave the suffix opaque. Pending headers, payloads and trailers
retain the known prefix for resume.

The opaque two-record vector accounts for 37/37 bytes, with 32 framing bytes
and five opaque payload bytes. The same offsets apply when the stream is
read through a nonzero source window. The remaining table vectors above
describe the independent lab observations.
