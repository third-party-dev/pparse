# FORMAT: weka

Status: metadata   Updated: 2026-12-14
(view implemented over `lazy/java_serialization`; confirmed on Weka 3.8.6 J48 and Instances samples only)
Blocked: none (container yannt-5bv.9 is done)
Producer(s): Weka 3.x (`weka.gui.explorer.ClassifierPanel` save, `weka.core.SerializationHelper.write/writeAll`, CLI `-d`)   Extensions: `.model` (also `.model.gz`), related `.bsi`, `.koml`, `.xstream`, `.xml`; datasets `.arff` / `.arff.gz`   Backlog: TASK-70   Beads: yannt-h9z

Resolution of the task name: "weka" is the Weka machine-learning toolkit (University of
Waikato, Java, GPL-3). The *model* artifact is a Java Object Serialization stream (`AC ED 00 05`):
the Explorer and `SerializationHelper` write the Java object of the trained scheme with
`ObjectOutputStream`, and the Explorer appends a second object, the training header
(`Instances`, string-free), in the same stream. It can be gzip-wrapped (`GZIPInputStream`
is applied when the file name ends in `.gz`). `ident/extensions.py` has one statement that
the sources contradict: its note "Serialization format: Java serialized .model / .arff
files" is wrong for `.arff`. ARFF is a plain-text dataset format (`@relation`, `@data`
tokens, `Instances.java:92,95`; loader `ArffLoader.java`), not a serialization, so it is
not a model file and not Java serialization; it needs no model parser. Serialized
datasets are a separate extension, `.bsi` ("binary serialized instances",
`Instances.java:89`), which is again a Java stream. The ident link
`https://github.com/Waikato/weka-3-8` returns 404; the mirrors are `Waikato/weka-3.8` and
`Waikato/weka-trunk` (both "no longer updated", last push 2022-08-10, GitHub API) and
`Waikato/weka` (default branch `main`). `.model` is a very common extension (shared with 15
other ident entries: bigdl, cntk, darknet, keras, lasagne, lightgbm, numpy, onnx, pickle,
pytorch, sentencepiece, sklearn, tensorrt, tflite, xgboost), so identification must be by
magic, not extension.

Does pparse need a Java-serialization container parser? Yes. A Weka `.model` is nothing
but a Java serialization stream (optionally behind gzip, which pparse already parses), and
pparse has no Java-serialization parser (`lazy/` has bzip2, flatbuffers, gguf, gzip, json,
om, onnx, pickle, protobuf, pytorch, safetensors, sevenzip, tar, xml, xz, zip; no `java`).
The same parser would also serve `.bsi`, Weka's other `.model`-like artifacts (clusterers,
filters), the legacy BigDL `.model` (FORMAT-bigdl.md:39,128) and DL4J `preprocessor.bin` /
`objects/*` members (FORMAT-dl4j.md:144). A Weka-specific layer on top is optional.

Priority note: Phase A: status=researched schema=official netron=yes samples=none blockers=container:Java serialization family=none(Java object serialization stream) effort=M

## Sources
Access date for all: 2026-12-04. Upstream Weka source = `https://raw.githubusercontent.com/Waikato/weka-3.8/master/weka/src/main/java/weka/...` (mirror, frozen 2022-08-10). Weka license: GPL-3 or later (header at `SerializationHelper.java:3-4`); facts only used here.

| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| Netron `source/weka.js` (local checkout dd82f5d, 252 lines) | RE reader, marked "Experimental" (line 2) | Match: file >= 5 bytes and first two bytes `AC ED` (weka.js:9-20), then `java.io.InputObjectStream` constructor requires length >= 5, signature `AC ED`, version `0x0005` (weka.js:46-63). Reads only `TC_OBJECT` (0x73) / `TC_STRING` (0x74) at top level (weka.js:69-86), class descriptors `TC_CLASSDESC` / `TC_REFERENCE` (handle base `0x7e0000`, line 95) / `TC_NULL` / `TC_PROXYCLASSDESC` (returned as null, line 130) (weka.js:88-135). `_classData` (the object field data) is entirely commented out (weka.js:137-181), and `open()` always throws `Unsupported type '<class>'` (weka.js:28-31). Registered for `.model` only (`view.js:7341`). | MIT. It only recognises the stream and the root class name. It does not read gzip, fields, arrays, block data, `TC_ARRAY`, `TC_ENUM`, long strings or a second root object. Not a usable parser. |
| Java Object Serialization Specification, "Object Serialization Stream Protocol" `https://docs.oracle.com/en/java/javase/21/docs/specs/serialization/protocol.html` | Official spec | Grammar and constants: `STREAM_MAGIC = 0xaced`, `STREAM_VERSION = 5`, `TC_NULL 0x70`, `TC_REFERENCE 0x71`, `TC_CLASSDESC 0x72`, `TC_OBJECT 0x73`, `TC_STRING 0x74`, `TC_ARRAY 0x75`, `TC_CLASS 0x76`, `TC_BLOCKDATA 0x77`, `TC_ENDBLOCKDATA 0x78`, `TC_RESET 0x79`, `TC_BLOCKDATALONG 0x7A`, `TC_EXCEPTION 0x7B`, `TC_LONGSTRING 0x7C`, `TC_PROXYCLASSDESC 0x7D`, `TC_ENUM 0x7E`, `baseWireHandle = 0x7E0000`, flags `SC_WRITE_METHOD 0x01`, `SC_BLOCK_DATA 0x08`, `SC_SERIALIZABLE 0x02`, `SC_EXTERNALIZABLE 0x04`, `SC_ENUM 0x10` (fetched and grepped locally; Oracle docs, copyright Oracle, facts only). | The authoritative schema for the container. Prior versions of the spec are identical for the constants used here (unconfirmed). |
| Weka `core/SerializationHelper.java` | Official source | `write(stream, o)`: `BufferedOutputStream` -> `new ObjectOutputStream` -> `writeObject(o)` (lines 207-219), no gzip. `writeAll(stream, Object[])`: same stream, `writeObject` per element (239-252). `readAll` loops `readObject` (390-399). `getObjectInputStream` wraps `BufferedInputStream` in an `ObjectInputStream` subclass with Weka package class-loader awareness (322-345). | `SerializationHelper` itself never applies gzip. |
| Weka `gui/explorer/ClassifierPanel.java` | Official source | `MODEL_FILE_EXTENSION = ".model"` (153); save: append `.model` if absent, wrap in `GZIPOutputStream` if the name ends in `.gz`, `writeObject(classifier)` then `writeObject(trainHeader.stringFreeStructure())` if non-null (2802-2820); load: `GZIPInputStream` if the name ends in `.gz`, `readObject()` as `Classifier`, then try a second `readObject()` as `Instances` header, ignoring failure (2865-2875). | Observation: because save appends `.model` when the name does not end in `.model`, the gzip branch on save is reachable only for names ending in `.gz` AND `.model`, which cannot both be the final suffix; gzip is thus practically a load/CLI/API matter (`x.model.gz`), unconfirmed on real files. |
| Weka `core/Instances.java`, `converters/ArffLoader.java` | Official source | `FILE_EXTENSION = ".arff"` (83), `SERIALIZED_OBJ_FILE_EXTENSION = ".bsi"` (89), `@relation` / `@data` (92, 95); `ArffLoader` extensions `.arff` and `.arff.gz` (`FILE_EXTENSION_COMPRESSED`, lines 64-65, 1120). `Instances.serialVersionUID = -19412345060742748L` (80). | ARFF is text, with optional gzip. |
| Weka `core/xml/XMLSerialization.java`, `KOML.java`, `XStream.java` | Official source | Alternative serializations: XML with root element `object` and DTD attributes `name`, `class`, `primitive`, `array`, `null`, `version` (XMLSerialization.java:114,117,123,144,167-180); KOML (`FILE_EXTENSION = ".koml"`, KOML.java:50, loaded via reflection of `fr.dyade.koala.xml.koml` classes, 62,125) and XStream (`".xstream"`, XStream.java:54), both needing third-party jars. | Optional formats; not what the Explorer produces by default. No sample seen. |
| Weka wiki "Serialization" `https://waikato.github.io/weka-wiki/serialization/` | Official docs | Explorer serializes classifier and training header together; `SerializationHelper.write/read` and `writeAll/readAll`; `-d` CLI option stores header (developer version). | Does not mention gzip, `.model` as required, XML, KOML or `.bsi`. |
| `tcalmant/python-javaobj` (GitHub) | Third-party reader (reference/oracle) | Python reader of Java serialization streams. Apache-2.0 (GitHub API). | Out-of-tree oracle only; do not vendor. |
| `NickstaDB/SerializationDumper` (GitHub) | Third-party dumper (reference/oracle) | Human-readable dump of a stream. MIT (GitHub API). | Out-of-tree oracle only. |

## Versions
| Format version | Producer versions | Differences from previous | Samples |
| --- | --- | --- | --- |
| Java stream protocol version 5 (`STREAM_VERSION = 5`, `AC ED 00 05`) | All JDK 1.2+ (spec text) | Only one stream version is defined by the spec. The Weka model is version-sensitive through `serialVersionUID` of each class: e.g. `Instances` -19412345060742748L (`Instances.java:80`), `AbstractClassifier` 6502780192411755341L (`AbstractClassifier.java:57`); class descriptors in a sample carry the UID of the producing Weka version. | none local |
| Weka version | `weka/core/version.txt`, `Version.java:42,86` (MAJOR.MINOR.REVISION) | Not recorded in the binary stream except indirectly via class UIDs (unconfirmed); XML serialization records it in the `version` attribute of `object` (XMLSerialization.java:180). | none local |

## Samples
The initial breadth pass had no local samples. The [Java serialization investigation](FORMAT-java-serialization.md#samples) later generated a small Weka 3.8.6 J48 model, the same model paired with a training header, a gzip-wrapped copy, and a populated Instances `.bsi`.
| File | sha256 | Size | Version | Source | License | Produced by (tool + command) |
| --- | --- | --- | --- | --- | --- | --- |
| (none) | - | - | - | A tiny sample can be produced locally with Weka (`java -cp weka.jar weka.classifiers.trees.J48 -t iris.arff -d j48.model`) or the Explorer "Save model"; the `-d` option and the Explorer are stated in the wiki page and ClassifierPanel.java:2802-2820. The command line itself is unconfirmed. | Weka GPL-3; iris.arff ships with Weka (unconfirmed license of the data) | Weka Explorer / CLI |

## Schema and family
- Schema: official (the Java serialization stream grammar, a spec, not a `.proto`); form: BNF in the Oracle spec; shippable: no file to ship (hand-written reader from a published spec). Class-specific layout (which fields a `J48` object has) comes from the Weka Java classes (GPL-3, facts only), or from the class descriptors inside the stream itself (every `TC_CLASSDESC` carries field names and types), so no external schema is needed to walk the stream.
- Netron reader: yes (`source/weka.js`), but only matching plus class-name detection; `open()` throws for everything (weka.js:28-31).
- Family (§4 catalog): none fits cleanly. Closest: "Zip of pickles + `data/<n>` blobs" through `lazy/pickle` (self-describing object stream with class names and references, `lazy/pickle/node.py`, `calls.py`) for the object-graph walking idea, and "Compressed/archived wrapper" for the optional gzip layer (`lazy/gzip`). The container, however, is a new "serialized object graph" type.

## Identification
- Magic / signature: `AC ED 00 05` at offset 0, verified in the Weka 3.8.6 lab fixtures against the published grammar (E5 for the stream header).
- Gzip wrapper: `1F 8B` at offset 0. The lab's gzip-wrapped Weka model expands to the same `AC ED 00 05` stream as the paired model. Explorer load/save checks the `.gz` filename suffix (ClassifierPanel.java:2810,2865).
- Cheap structural checks (<=4 KiB head): the paired model has `TC_OBJECT`, `TC_CLASSDESC`, a u16 name length, the modified UTF-8 name `weka.classifiers.trees.J48` and the descriptor SUID, flags and field count. The `weka.` class prefix supplies evidence for a Weka-specific match.
- Tail: a Weka Explorer model ends with the end of the second root object (the header `weka.core.Instances`), a `TC_ENDBLOCKDATA 0x78` is common for custom `writeObject` classes (spec); no fixed trailer (unconfirmed).
- Distinguish from: generic Java serialization (same magic; Weka only by `weka.` class names, e.g. KNIME/Spark/DL4J/BigDL streams); other `.model` formats (xgboost, sentencepiece protobuf, pickle `80 04` / `80 05` (pickle protocol markers, unconfirmed), cntk, darknet text); `.arff` (text, starts with `%` comment or `@relation`, E1 by Instances.java:92); Weka XML (`<?xml` then `<!DOCTYPE object`, unconfirmed beyond XMLSerialization.java:167-180).
- Probe design: Rank.MAGIC on `AC ED 00 05` for the container (claimed by a future `java` serialization parser), with a Weka-specific view on top (Rank.STRUCTURE on the first class name `weka.*`); gzip handled by the existing wrapper. `.model` as a weak signal only.

## File map
The generated pair has a header at `[0,4)`, the J48 root at `[4,3162)`, and the Instances training header at `[3162,3208)`. The classifier-only file matches the first 3162 bytes exactly. Custom `writeObject` slots can include raw default fields as well as tagged block data. See the [container file map and custom layouts](FORMAT-java-serialization.md#file-map).

## Structures
Container structure is the Oracle spec grammar, implemented in `lazy/java_serialization` (see FORMAT-java-serialization.md). Weka adds no byte-level structure: the view `view/weka.py` reads the parsed records. Observed on Weka 3.8.6 (E4, class descriptors in the stream):

| Class | Fields used by the view | Evidence |
| --- | --- | --- |
| `weka.core.Instances` (SUID -19412345060742748) | `m_RelationName` string, `m_ClassIndex` int, `m_Attributes` ArrayList of `Attribute`, `m_Instances` ArrayList of rows | E4, j48.model root 2 and tiny.bsi |
| `weka.core.Attribute` | `m_Name`, `m_Index`, `m_Type` int (0 numeric, 1 nominal confirmed E2 on tiny.bsi; 2 string, 3 date, 4 relational from Attribute.java, unconfirmed), `m_AttributeInfo` | E2 |
| `weka.core.NominalAttributeInfo` | `m_Values` ArrayList of strings | E4 |
| `weka.classifiers.trees.J48` | scalar config (`m_CF` 0.25, `m_minNumObj` 2, ...) and `m_root` tree | E4 |

## Tensors
Weka has no tensor table. The view lists every Java primitive array as a tensor named by its field path from its root (`0:J48/m_root/m_sons/[1]/m_localModel/m_distribution/m_perClass`; `[i]` is a collection or array element; roots are numbered in file order). dtype from the Java type code (`D` F64, `F` F32, `I` I32, `J` I64, `S` I16, `B` I8, `C` U16, `Z` BOOL), shape `[count]`, big-endian data read on demand from `[offset, offset+count*width)`. A `[[D` array is a parent with one tensor per row. Shared arrays (`TC_REFERENCE`) are not listed twice. j48.model: 10 F64 tensors (class counts of the tree distributions, values cross-checked against the generating data); tiny.bsi: 8 tensors `m_AttValues` equal to the eight generated rows (E3).

## Graph
Not applicable. A Weka model is a Java object graph (J48 is a tree under `m_root`/`m_sons`, other learners are rule sets, coefficient arrays...), not a dataflow graph, so the common Graph view (`pparse-graph`) is not used. `Weka.path()` exposes the owner tree of every record; handle edges are in `JavaSerialization.references()`.

## Provenance metadata
`Weka.metadata()`: stream version, roots with class name, SUID, offset and length, classifier class, header relation name. `Weka.classifier()` returns scalar config fields (the learner options as stored). `Weka.header()` returns relation, class index, attributes (name, index, type, nominal values) and row count. The producing Weka version is not stored; class SUIDs are the only version trace.

## Companion files and dependencies
- Container without a pparse parser: Java serialization (`AC ED 00 05` stream). pparse-cont task: TASK-18.9 "pparse-cont: Java serialization" (created 2026-12-04).
- Embedded format: optional gzip layer (pparse has `lazy/gzip`).
- Training header is a second root object in the same file, not a companion file (ClassifierPanel.java:2813-2818).
- Datasets (`.arff`, `.arff.gz`) are separate text files, not required to read a model.

## Schemas
none.

## Inferences
- The second root reuses the Instances descriptor from inside the classifier and shares the same handle namespace (E3). See the [Java serialization investigation](FORMAT-java-serialization.md#custom-class-slots).

## Open questions / next session
- Phase B/E done for J48 and Instances only. Other learners (Logistic, SMO, MultilayerPerceptron, SimpleLinearRegression) are untested; their custom `writeObject` slots stay opaque in the generic container reader, so coverage may be lower than J48's.
- Compare an Explorer-produced model with the API-generated pair. Verify what `stringFreeStructure()` retains and whether externally produced models use gzip.
- Decide the scope of the Java-serialization container parser: class descriptors, object graph with handle table, `TC_BLOCKDATA` skipping, `TC_ARRAY` of primitives as tensor-like regions, `TC_RESET`, `TC_LONGSTRING`, `TC_ENUM`, proxy classes, externalizable classes (no field data, needs class knowledge).
- Verify custom class layouts before following their token boundaries. The lab's JDK collections write raw default fields followed by tagged annotations. Keep the block payloads opaque.
- Which Weka learners hold numeric arrays worth exposing as tensors (Logistic, SMO, MultilayerPerceptron, SimpleLinearRegression) - read the Weka classes for `double[]` fields.
- Weka XML / KOML / XStream serializations: any real samples? `.xml` is not enforced (XMLSerialization.java:1811-1832 is a test main); KOML/XStream need third-party jars. Treat as out of scope unless samples appear.
- Siblings with no task and not created here: none. (BigDL legacy Java serialization and DL4J `objects/*` would reuse the same Java-serialization parser: FORMAT-bigdl.md:128, FORMAT-dl4j.md:144.)
- Netron: could extend `weka.js` only for `TC_ARRAY` etc.; not needed.

## Test vectors
Weka view (tests/unit/test_weka.py, samples from the lab README; tests skip when absent, or set `WEKA_SAMPLES`): j48.model 3176/3208 bytes interpreted (99.00%), 2 roots at 4 and 3162, 10 tensors; j48-only.model 3134/3162; tiny.bsi 1440/1468 (98.09%), 8 tensors, 8 rows. Remaining bytes are opaque block-data payloads (collection capacity/size framing).
See the [container test vectors](FORMAT-java-serialization.md#test-vectors) for root offsets, fixture sizes and expected coverage.
