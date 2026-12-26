# CBOR Value profile v1

Value uses the schema in [value.cddl](cddl/value.cddl). Tags 40001 through
40004 are provisional and require registration before interchange outside
this version. Tags 2 and 3 encode integers larger than the native CBOR
integer range. Other tags and CBOR simple values outside null and booleans
are rejected. Native CBOR maps are not Values; they appear only in messages (see "Messages").

Integer, length and tag arguments use their shortest representation.
Strings, arrays and tags use definite lengths. UTF-8 text must be valid.
Tag 2 stores the unsigned magnitude in big-endian bytes. Tag 3 stores
the magnitude of -1 minus the integer. Magnitudes have no leading zero,
and values representable in CBOR major types 0 or 1 use those types.

Floating point preserves its original IEEE 754 binary16, binary32 or
binary64 width and preserves negative zero. Each width uses one positive
quiet NaN bit pattern, with payload zero. Infinity is permitted. Float width
is part of the Value identity, so equal numerical values at different widths
have different encodings. This rule differs from RFC 8949 section 4.2.1,
which requires the shortest floating-point width. Other applicable core
deterministic rules apply. Ordered maps use tag 40003 and arrays of pairs,
so pair order and duplicate keys are preserved.

A host configures maximum nesting depth, number of items, individual text
and byte-string length, and total encoded size. Decoders check lengths
against both remaining bytes and limits before allocation. Exceeding a
limit or encountering malformed, truncated or unsupported input returns
an error. Depth counts the outermost item as one. Item count includes
tags and their contained items. Total size is the complete CBOR item.

Default limits, used by the shared vectors when a case gives no `limits`
and by hosts that are not configured otherwise: depth 64, items 1,048,576,
string bytes 16,777,216 (one text or byte string), total bytes 67,108,864.

A Value decoder also checks the contents of every profile tag: tag 40001 is
an array of exactly a text string and a byte string; tags 40002 and 40004
are arrays of exactly three and two unsigned integers; tag 40003 is an array
whose items are arrays of exactly two Values; tags 2 and 3 hold a byte
string. Anything else under these tags is invalid.

NaN is canonicalized to one bit pattern per width, so a NaN payload is not
kept in a float Value. A parser that must keep the exact bits of a NaN read
from its input records the raw bytes (as `bytes` or a `span`) next to the
float.

## Messages

Step messages, manifests, RPC frames and store dump records are **messages**:
CBOR items under the same canonical rules, plus native CBOR maps with these
restrictions. A message map has text-string keys only, no duplicate keys,
and keys sorted in RFC 8949 section 4.2.1 order (bytewise lexicographic
order of the encoded keys). Its members are fixed by the CDDL of the
message. Every Value inside a message (a field typed `value` in the CDDL)
follows the Value rules above, so a native map is never a Value, even inside
a message. A message decoder knows from the schema which fields are Values.

## Examples

The notation follows RFC 8949 section 8. Integer tags and lengths in the
examples use preferred width. The float suffix makes its width explicit.

| Type | Diagnostic notation |
| --- | --- |
| null | `null` |
| boolean | `true` |
| integer | `-7` |
| bigint | `2(h'010000000000000000')` |
| float | `1.5_2` |
| UTF-8 text | `"hello"` |
| encoded text | `40001(["latin-1", h'e9'])` |
| bytes | `h'00ff'` |
| span | `40002([1, 4, 8])` |
| list | `[true, 2]` |
| map | `40003([["a", 1], ["a", 2]])` |
| node reference | `40004([12, 1])` |

JSON projection follows RFC 8949 section 6.1. Bytes become base64 strings.
UTF-8 text becomes a JSON string. Encoded text projects its raw bytes as
a base64 string. A span projects as `[source, offset, length]` and a node
reference as `[id, generation]`. A pair map projects as an object only
when all keys are distinct UTF-8 text, otherwise it projects as an array
of pairs. Lists project recursively. Big integers project as JSON numbers,
which may lose precision in readers. Nonfinite floats project as null.
Numeric type, float width and negative zero may be lost. JSON input for
configuration and fixtures cannot reconstruct all Value distinctions.

References: [RFC 8949](https://www.rfc-editor.org/rfc/rfc8949.html),
[RFC 8610](https://www.rfc-editor.org/rfc/rfc8610.html).
