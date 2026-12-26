# FORMAT: Java Object Serialization

Status: parser implemented | Updated: 2026-12-13
Blocked: none for standard stream framing. Arbitrary custom class slots and V1 external data have no proven generic boundaries.  
Producers: Java `ObjectOutputStream`, including Weka 3.x. Extensions: `.ser`, Weka `.model` / `.bsi`, or application-specific names. Beads: `yannt-5bv.9`.

## Sources

Accessed 2026-12-13.

| Source | Kind | Scope and license |
| --- | --- | --- |
| [Java Object Serialization Specification §6](https://docs.oracle.com/en/java/javase/25/docs/specs/serialization/protocol.html) | Official | Stream grammar, handles, class descriptors, modified UTF-8 and protocol modes. Oracle documentation. Use layout facts. |
| [Java Object Serialization Specification §2](https://docs.oracle.com/en/java/javase/25/docs/specs/serialization/output.html) and [OpenJDK ObjectOutputStream](https://raw.githubusercontent.com/openjdk/jdk/master/src/java.base/share/classes/java/io/ObjectOutputStream.java) | Official | Custom writers, transfer between raw fields and block mode, and protocol behavior. Oracle documentation and GPL-2.0-only with Classpath exception for the source. |
| [OpenJDK ObjectStreamConstants](https://raw.githubusercontent.com/openjdk/jdk/master/src/java.base/share/classes/java/io/ObjectStreamConstants.java) | Official implementation | Magic, stream version, tokens and descriptor flags. GPL-2.0-only with Classpath exception. |
| [Weka serialization](https://waikato.github.io/weka-wiki/serialization/) | Official application documentation | `SerializationHelper`, training-header object and a reproducible J48 example. Weka source is GPL. Documentation redistribution terms were not established. |
| [Netron weka.js](https://raw.githubusercontent.com/lutzroeder/netron/main/source/weka.js) | Experimental third-party reader | Java signature and Weka root class descriptor recognition. `open()` raises an unsupported-type error. MIT. |
| [SerializationDumper](https://github.com/NickstaDB/SerializationDumper) | Third-party static reader | Candidate oracle for token and handle order in controlled fixtures. MIT. |

Local evidence comes from OpenJDK 26.0.2 and Weka 3.8.6. The JDK class-writer order was cross-checked with `javap -p -c` on the installed JDK. The lab writers and recorded expectations are under [tests/labs/java-serialization](../../tests/labs/java-serialization/README.md).

## Versions and family

The stream header version is `5`. Java's separate writer protocol mode selects legacy V1 or the default V2 introduced with JDK 1.2. Both use the same header, confirmed on the two Externalizable fixtures (E3). The first distinguishing byte is the externalizable class descriptor flag byte, not a different stream version. V2 bounds external data with block-data tokens and an end marker. V1 `Externalizable` payloads may have no generic end boundary. Class SUIDs are class compatibility identifiers.

The official grammar is human-readable and supports a handwritten state machine. There is no upstream machine-readable schema to ship. The closest family is the object stream inside the catalog's “Zip of pickles” row. Reuse `lazy/pickle` as the reference for a static token walk with reference IDs, and `lazy/gzip` for wrapped Weka streams. Netron has a limited Weka reader and no bundled serialization schema.

## Identification

- At offset 0, require `AC ED 00 05` (two big-endian u16s). A matching header supports `Rank.MAGIC`. A bounded legal root token and consistent lengths or a class descriptor can strengthen it to `Rank.STRUCTURE`.
- Check for an early root such as `TC_STRING` (0x74), `TC_OBJECT` (0x73), or `TC_ARRAY` (0x75). A `TC_OBJECT` may begin with `TC_CLASSDESC` (0x72). Include bounds for its name and modified UTF-8 length. The stream can have several roots and has no fixed EOF marker.
- Weka's `.model` is a weak hint. A class name under `weka.` can support an application-level match. A gzip signature identifies the wrapper. The Java signature belongs inside its decompressed bytes. Java class files (`CA FE BA BE`), JAR/ZIP and Python pickle use other envelopes.

## Samples

All fixture input data was authored locally. Both writers only produce files. No binaries or third-party packages are stored in the repository. Exact SHA-256 digests and test ranges for all files are in [observations.json](../../tests/labs/java-serialization/observations.json). Build commands are in the [lab README](../../tests/labs/java-serialization/README.md).

| Sample | Size | Writer and variant | What it exercises |
| --- | ---: | --- | --- |
| `handles.ser` | 59 | OpenJDK, default mode | Byte-identical to the Phase A sample. Short string, int array, handle reuse and reset. |
| `default-fields.ser` | 248 | OpenJDK, default mode | Superclass data, object and object-array self-references, enum constant and Class value. |
| `strings-and-blocks.ser` | 132134 | OpenJDK, default mode | Modified UTF-8, 65535/65536-byte boundary, long and short block records. |
| `custom-0.ser`, `custom-1.ser`, `custom-2.ser` | 77 / 73 / 77 | OpenJDK, same class and default mode | Default fields first, absent, and after one block record. |
| `external-v1.ser`, `external-v2.ser` | 63 / 66 | OpenJDK, explicit modes 1 and 2 | Identical application values with different external framing. |
| `j48-only.model`, `j48.model` | 3162 / 3208 | Weka 3.8.6 `SerializationHelper.write` / `writeAll` | Trained J48 alone and followed by empty training-header Instances. |
| `j48.model.gz` | 1495 | Java gzip around paired model | Exact decompressed match to `j48.model`. This wrapper was produced in the lab. |
| `tiny.bsi` | 1468 | Weka 3.8.6 `SerializationHelper.write` | Standalone populated Instances object with eight generated rows. |

## File map

Half-open byte ranges use the stream origin. The phase B walk consumed each range in order, using the known generating class for custom cases. Coverage below is byte accounting for the observed fixtures, before implementation.

| Fixture | Ranges in file order | Evidence |
| --- | --- | --- |
| `handles.ser` | `[0,4)` header, `[4,13)` string, `[13,44)` int array, `[44,49)` reference, `[49,50)` reset, `[50,59)` string | E5 grammar and exact extent |
| `default-fields.ser` | `[0,4)` header, `[4,125)` inherited object, `[125,170)` object array, `[170,242)` enum, `[242,248)` class | E5 grammar and exact extent |
| `strings-and-blocks.ser` | `[0,4)` header, strings `[4,18)`, `[18,65556)`, `[65556,131101)`, blocks `[131101,132130)` and `[132130,132133)`, null `[132133,132134)` | E5 framing. Opaque payloads are `[131106,132130)` and `[132132,132133)`. |
| Custom variants | All share `[0,48)` header, token, descriptor. The custom slot is `[48,70)`, `[48,66)`, or `[48,70)` respectively, followed by a 7-byte string root. | E4 with writer layout. Generic reader leaves `[48,EOF)` opaque. |
| External V1 | `[0,41)` header, token, descriptor. `[41,56)` external body, `[56,63)` following string. | E4 with writer layout. Generic reader leaves `[41,63)` opaque. |
| External V2 | `[0,41)` header, token, descriptor. `[41,47)` block, `[47,58)` object, `[58,59)` terminator, `[59,66)` following string. | E5 framing. Opaque payload is `[43,47)`. |
| Weka pair | `[0,4)` header, `[4,3162)` J48, `[3162,3208)` Instances. The first 3162 bytes equal the complete single-root file. | E4 structural walk with the collection layouts below and E3 independent writer comparison. |
| Weka gzip | `[0,10)` header, `[10,1487)` DEFLATE, `[1487,1495)` gzip trailer. Child stream is the Weka pair. | E4 from gzip bytes and byte-for-byte decompression. |
| `tiny.bsi` | `[0,4)` header, `[4,1468)` populated Instances. | E4 structural walk and exact EOF. |

## Structures

| Structure | Fields in wire order | Evidence |
| --- | --- | --- |
| Stream header | u16 BE magic `0xaced`, u16 BE version `5` | E5, all fixtures |
| Ordinary descriptor `0x72` | u16 BE byte-length plus modified UTF-8 class name, i64 BE SUID, implicit descriptor handle, u8 flags, u16 BE field count, fields, annotation ending in `0x78`, superclass descriptor or reference/null | E5, multiple observed descriptors |
| Field descriptor | u8 kind `B/C/D/F/I/J/S/Z/L/[`, u16 BE byte-length plus modified UTF-8 field name. `L` and `[` also have a serialized type string or reference. | E5, both forms in `default-fields.ser` |
| Object `0x73` | Descriptor or reference, implicit object handle, then serializable slots from oldest superclass to leaf. A default slot has primitive values in descriptor order, then object values in descriptor order. Widths: B/Z 1, C/S 2, F/I 4, D/J 8 bytes. Primitive multi-byte values use BE. | E5, inheritance and self-reference fixture |
| Array `0x75` | Array descriptor or reference, implicit handle, signed i32 BE element count, then values. Width for a primitive array comes from its descriptor. Reference arrays are nested token streams. | E5, `[I` data at 36–44 and object-array reference at 165–170 |
| String `0x74` / long string `0x7c` | Implicit handle, u16 / i64 BE byte length, modified UTF-8 bytes | E5, NUL is `c0 80`, U+1F600 is `ed a0 bd ed b8 80`, and writer changes token at 65536 encoded bytes |
| Class `0x76` / enum `0x7e` | Descriptor or reference, implicit handle. Enum also has a serialized string for its constant name. | E5, offsets 242 and 170 respectively |
| Block data `0x77` / long block `0x7a` | u8 / i32 BE length followed by opaque bytes. `0x78` closes the enclosing annotation, when one exists. | E5, short/long records and V2 Externalizable |
| Null / reference / reset | `0x70` has no body. `0x71` has a u32 BE handle. `0x79` starts a fresh handle namespace based at `0x7e0000`. | E5, reset and cycles checked |
| Proxy descriptor `0x7d` and exception `0x7b` | The grammar defines the proxy interface list and the exception's handle resets. | Source only, fixture verification pending |

Flags checked on samples: `SC_WRITE_METHOD=0x01`, `SC_SERIALIZABLE=0x02`, `SC_EXTERNALIZABLE=0x04`, `SC_BLOCK_DATA=0x08`, `SC_ENUM=0x10`. Handle assignments are implicit. A descriptor enters the table before its field type strings. An object or array enters after its descriptor and before its body. The self-references resolve without traversing their target. Use a reset generation alongside handle numbers to distinguish values that reuse the same integer handle.

### Custom class slots

The three `JdkFixtures$Custom` files have an identical 48-byte prefix, including name, SUID, flags and declared int field. Raw default fields start at offset 48, are absent, or start at offset 52 after the first block. There is no token for entering the raw field section. A descriptor and `SC_WRITE_METHOD` cannot select the right layout (E3 differential with known writer). A bare `0x78` scan cannot prove a boundary either. The V1 external body has the same problem, while V2 has typed block framing and a terminator.

The Weka samples are traversable using these observed default-fields-first JDK layouts. The class data then continues as tagged annotation contents through `TC_ENDBLOCKDATA`. The block payloads stay opaque. The matching name, SUID, flags and fields select candidate layouts within an explicitly selected profile. They do not prove which writer generated arbitrary input.

| Class | SUID | Serialized field signature | First custom slot in paired model |
| --- | ---: | --- | ---: |
| `java.util.ArrayList` | 8683452581122892189 | `I size` | 2307 |
| `java.util.Hashtable` | 1421746759512286392 | `F loadFactor, I threshold` | 2709 |
| `java.util.HashMap` | 362498820763181265 | `F loadFactor, I threshold` | 2943 |

All three have flags `0x03`. Layout order was verified against the installed OpenJDK class writer bytecode, and a static walk using it reached both Weka roots and EOF (E4). The final Instances root reuses descriptor handle `0x7e0029`, proving the two roots share a handle namespace (E3).

## Tensors, graph and provenance

Primitive arrays give element kind, length and a byte extent. They do not encode general model tensor names or multidimensional tensor metadata. The container records an object graph through handles. Weka classifier semantics and any model graph belong to the Weka layer. Provenance includes stream version and class names, SUIDs and flags. The producing Java or Weka release is recorded in fixture metadata and has no verified global wire field.

## Companion files and dependencies

Plain Java streams need no companion. `lazy/gzip` can expose a decompressed Java stream, and ZIP readers can expose members such as DL4J `preprocessor.bin`. Weka `.bsi` is a root Instances object in the verified fixture. Legacy BigDL and DL4J application payloads remain unverified in this pass.

## Test vectors and coverage

Expected decoded coverage counts typed primitive-array bytes as understood even if their node is unloaded. It excludes opaque block payload and any suffix after an unsupported slot. Known extents still account for every byte in each listed case.

| Fixture | Expected understood bytes |
| --- | ---: |
| `handles.ser` / `default-fields.ser` | 59/59 (100%) / 248/248 (100%) |
| `strings-and-blocks.ser` | 131109/132134 (99.22%) |
| Unknown custom variants, generic mode | 48/77, 48/73, 48/77 (62.34%, 65.75%, 62.34%) |
| `external-v1.ser` / `external-v2.ser` | 41/63 (65.08%) / 62/66 (93.94%) |
| `j48.model`, generic / observed collection profile | 2307/3208 (71.91%) / 3176/3208 (99.00%) |
| `tiny.bsi`, observed collection profile | 1440/1468 (98.09%) |

## Open questions / next session

- Compare the observed collection layouts against another JDK release before extending profile coverage. Compare a different Weka classifier, then verify BigDL and DL4J sample-specific slots in their consumer tasks.
- Add controlled proxy and exception fixtures before decoding these branches. Unknown custom layouts and V1 external bodies should remain opaque from the first unproven slot.

Phase A: status=identified schema=official netron=yes samples=local blockers=none family=Zip of pickles + data/<n> blobs effort=L

## Parser behavior

`pparse java-serialization view PATH` exposes ordered roots, descriptors,
epoch-qualified handle references and bounded primitive-array bytes. Add
`--collection-profile` to recognize the three signature-checked JDK
collection classes listed above. Generic mode stops at the first unknown
custom slot. The reader preserves V1 external bodies and unsupported proxy
and exception streams as opaque at their first unproven boundary. It never
executes serialized code or instantiates a Java class.

The OpenJDK and Weka lab files match the root offsets and interpreted byte
totals in the tables above. With the profile selected, the J48/Instances
stream reaches its second root at 3162 and maps 3176 of 3208 stored bytes as
interpreted. The BSI stream maps 1440 of 1468 bytes. Tagged block payloads
account for the rest. GZIP and ZIP wrappers expose the same Java probe
through their usual scanner extraction routes.
