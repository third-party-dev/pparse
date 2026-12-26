# FORMAT: ubjson (container)

Status: complete   Updated: 2026-12-07
(complete = every Draft 12 marker and container form is parsed and tested on generated data. No real file has been read)
Blocked: none
Producer(s): UBJSON libraries, XGBoost        Extensions: `.ubj` (also `.ubjson`)        Backlog: TASK-18.10

UBJSON is a container, not a model format. XGBoost (TASK-71, [FORMAT-xgboost.md](FORMAT-xgboost.md)) is the first user.

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| https://ubjson.org/type-reference/ and its `value-types/`, `container-types/` pages (accessed 2026-12-07 through a fetch agent) | official (spec) | markers, optimized containers, no-op | The pages do not list the integer types allowed for lengths; `i U I l L` is inferred from the string rule and examples |

## Samples
None real. `tests/unit/fixtures_ubjson.py` is a stdlib encoder.

## Identification
No magic. The probe walks the markers of a value starting `[` or `{`.
- `STRUCTURE`: the walk consumes the whole file, or covers the head and the name ends `.ubj`/`.ubjson`.
- `EXTENSION`: the name alone.
- Data made only of `[]{}` is left to the JSON parser.

## Structures
Big-endian. A file is one or more values back to back.

| Marker | Value | Payload |
| --- | --- | --- |
| `Z` `T` `F` | null, true, false | none |
| `N` | no-op | none; skipped |
| `i` `U` `I` `l` `L` | int8, uint8, int16, int32, int64 | 1, 1, 2, 4, 8 |
| `d` `D` | float32, float64 | 4, 8 |
| `C` | char (0-127) | 1 |
| `S` / `H` | string / high-precision number | length, bytes |
| `[` | array | optional `$ type`, optional `# count`; ends with `]` if there is no count |
| `{` | object | same header; each entry is a key (length, bytes; no `S`) and a value; ends with `}` |

A length or count is an integer marker and its value, not negative. `$` requires `#`, and the elements of a typed
container have no markers. BJData markers (`u m M h`) are not UBJSON and are rejected.

## Parser and view
Code: `lazy/ubjson/`, `view/ubjson.py` (`Ubjson`), `pparse ubjson view PATH`.

Tree:
- The root is a list of the top-level values.
- Null, bool, numbers, char and string are plain values. A string or key that is not valid UTF-8 stays bytes.
- An array or object is a node holding a list or dict. A repeated key turns an object into a list of `[key, value]` lists (`ctx().pairs`).
- An array typed `i U I l L d D C` is one `typed` node: `ctx().dtype`, `count`, `size`; its value is the raw bytes.
- An array typed `Z T F N` is one `repeat` node with value `None`; the count is never expanded.
- Containers typed `S H [ {` and typed objects are parsed element by element (an `N`-typed object has `None` values).
- A high-precision number is an `H` node holding its digits as text.
- A payload longer than `defer_bytes` (default 64 KiB; 0 defers every non-empty one) stays unloaded until `.value` is read.

Errors: data that ends early is `EndOfDataException` and can be resumed. A bad marker, a negative length or a size
above 2^62 is `UnsupportedFormatException`.

View: `values`, `document`, `typed_arrays()` (`path, dtype, count, offset, length`), `decode(node)` and `coverage()`.

Limits:
- No depth limit and no recursion.
- A file cut exactly between two top-level values loads as complete and does not resume when it grows.
- After an XML resume a payload node's `length()` can be too long; `ctx().size` and `typed_arrays()` are right.

## Tensors, Graph, Provenance metadata
Not applicable to the container. Typed arrays give formats on top of it the offset, length and dtype of bulk data.

## Open questions
1. No real sample has been read.
