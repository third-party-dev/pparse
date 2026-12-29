# Value vectors

Run `python3 generate.py` in this directory to regenerate `cases.json`
(standard library only; the output is deterministic).

Each record has:

| Field | Meaning |
|---|---|
| `name` | unique name |
| `diagnostic` | RFC 8949 section 8 diagnostic notation, for valid cases; `_1`, `_2`, `_3` give float16, float32, float64 |
| `hex` | the exact CBOR bytes |
| `valid` | whether a strict Value decoder accepts it |
| `reason` | the rule an invalid case breaks |
| `limits` | host limits for the case (`depth`, `items`, `string_bytes`, `total_bytes`); `null` means the defaults in [cbor-profile.md](../cbor-profile.md) (depth 64, items 1,048,576, string bytes 16,777,216, total bytes 67,108,864) |
| `cddl` | `"reject"` when CDDL validation alone must also reject the case |

Coverage: integers at every head width and both signs, bigints, null and
booleans, text (empty, UTF-8, long), encoded text, bytes, empty and nested
lists, maps of pairs (duplicate keys, non-text keys, nested), spans, node
references, floats at all three widths (finite, ±0, ±infinity, subnormal,
the canonical NaN, width kept). Invalid cases cover non-minimal heads,
indefinite lengths, reserved additional information, invalid UTF-8,
truncation, trailing bytes, non-canonical NaNs, non-canonical bigints,
unknown tags and simple values, malformed profile-tag contents, native maps
and every decode limit.

A decoder conformance test decodes every case with its limits: valid cases
must decode and re-encode to the same bytes, invalid cases must fail.

# Hunt vectors

`python3 generate_hunt.py` writes `hunt.json`, for [hunting.md](../hunting.md):

| Part | A case is |
|---|---|
| `messages` | a request or a reply of a hunt: `diagnostic` and `item` are the request or the result alone (schema rule `rule`), or of an invalid one only the piece that is wrong; `hex` is the output or input (`kind`) that has it. `valid`, `reason` and `cddl` are as above |
| `identifications` | an `identification` object with tags, good or not |
| `judges` | what a host makes of the steps of a plugin, also of a hostile one: the plugin of the entry `f`, with a tag `t` at 8 and a tag `u` anywhere, answers with each of `outputs` in turn, the last one again and again; `null` is a trap. `verdict` is what the hunt plugin gets for the hit, and `judge` what the manifest says |
| `sweeps` | `entries` (name to `identification` in hex), `data`, the arguments of a sweep, and the `hits` and `next` of its answer. `space` and `range` are from and to, `to` not included |

The expected hits are from a slow search in the generator that follows the words of the specification.

# Fields vectors

`python3 generate_fields.py` writes `fields.json`, for [fields.md](../fields.md): what a host makes of the answers of a plugin, also of a hostile one. `outputs` are its
answers in turn, the last one again and again; `null` is a trap. `answer` is a reason, or the fields as `get --fields` prints them. The node that is asked about is in the generator.

# Map vectors

`python3 generate_map.py` writes `map.json`, for "Maps" in [step-contract.md](../step-contract.md): what a host reads from a mapped source, scans and sweeps, with a good and a hostile plugin. The generator says what the texts of a case mean. `--check` only compares.

# Catalog vectors

`python3 generate_catalog.py` writes `catalog.json`, for "The catalog" in [hunting.md](../hunting.md): files, good and bad, with `diagnostic`, `hex`, `valid`, `reason` and `cddl` as above. `--check` only compares.

# Frame vectors

`python3 generate_frames.py` writes `frames.json`, for "Frames" in [hunting.md](../hunting.md): a recipe (`frame`, as CBOR), the bytes it is used on, and what both hosts have to say. `--check` only compares.

# Source vectors

`python3 generate_source.py` writes `source.json`, for [source.md](../source.md); `--check` only compares.

| Part | A case is |
|---|---|
| `messages` | a request or an answer (schema rule `rule`), as `diagnostic` and `hex`. `valid` and `cddl` are as above |
| `sessions` | `steps`, in order: the request of the host (`ask`, `ask_hex`), the answer (`say`, `say_hex`; `say` is null if the bytes are no message), and what the host makes of it. `cancel` is sent before the answer comes |

`outcome` is `ok`, `error` (the source answered with an error, and the session goes on), or `{"refused": n}` for the rule in "What the host checks" that is broken; the session ends there. The sessions `file`, `bucket`, `halted` and `physical` are the four
cases of the specification.
