# FORMAT: Protocol Buffers text format

Status: implemented in `thirdparty.pparse.lazy.protobuf_text` (TASK-18.2, `yannt-5bv.2`)

The same text grammar is used by Caffe and Caffe2 network definitions, TensorFlow graph and SavedModel
configs, MediaPipe calculator graphs, and NNabla network files. Schema information determines which message
type the file represents and whether a field is a string, bytes, an enum, or another protobuf type.
[Protocol Buffers Text Format Language Specification](https://protobuf.dev/reference/protobuf/textformat-spec/)

## Identification

The probe examines at most 4 KiB. A recognizable field prefix in a `.pbtxt`, `.prototxt`, or `.nntxt`
sample receives a structural match. These suffixes can also give an extension match for incomplete text.
Other names, including `.txt` and `.pt`, need a nested field with a colon for a structural match.
Text format has no magic bytes.

## Parsing and view

Use `pparse protobuf-text view --print PATH` to inspect a file. The `ProtobufText` view provides
`fields()` to iterate in source order, `fields(name)` to select repeated occurrences, and
`fields(name, message=child)` to query a nested message. `to_python()` replaces nodes with plain
lists and dictionaries.

Each message holds an ordered list of records with `name`, `kind`, `value` and the field's byte `offset`.
A list holds item records with the same shape except for the name. Messages and explicit lists have child
nodes over their delimiters and contents. Their positions and record offsets use the enclosing data
source's byte coordinates, including when the parser runs on a slice.

The reader handles UTF-8, `#` comments, braces and angle brackets, optional field separators, qualified
extension names, expanded `Any` names, repeated fields, and scalar or message lists. Adjacent quoted
literals combine into bytes after processing byte and Unicode escapes. Integer, float and identifier
values retain their spelling. For example, `077` is an integer token, `1.0f` is a float token and `true`
is an identifier token. Callers with a descriptor can interpret or coerce these values.

The sequential grammar loads required child nodes through the iterative parser driver. An unknown
field name is retained in the result. Descriptor validation, wire-format encoding and model-specific
graph conversion are downstream concerns.

## Partial input

Errors identify the offending byte. An unfinished field, token or delimited value waits for more data
and can resume from an XML checkpoint. At the end of available data, a syntactically complete top-level
message also constitutes a complete document. A cut at such a boundary gives no indication that more
fields or bytes belong to the same document.

## Test vectors

Generated Caffe, Caffe2 and GraphDef-style configs cover common record shapes. The Protocol Buffers runtime
provides an independent oracle for typed examples. Tests also cover malformed input, deep nesting,
parsing inside a bounded extraction, field ranges, scanner and CLI integration, and XML resume.
