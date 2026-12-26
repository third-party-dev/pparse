# FORMAT: NumPy NPY and NPZ

Status: tensors, static object-pickle inspection, and archive member discovery
Updated: 2026-12-15
Producers: NumPy `save`, `savez`, `savez_compressed` and tools that use them
Extensions: `.npy`, `.npz`
Beads: `yannt-x0n`

NPY stores one ndarray. NPZ stores one NPY file per array in a ZIP archive.
Joblib, standalone pickle, and MegEngine use their own formats. See
[Joblib](FORMAT-joblib.md) and [MegEngine](FORMAT-megengine.md).

## Sources

| Source | Kind | Evidence and license | Accessed |
| --- | --- | --- | --- |
| [NumPy format manual](https://numpy.org/doc/stable/reference/generated/numpy.lib.format.html) and [format reader and writer](https://github.com/numpy/numpy/blob/main/numpy/lib/_format_impl.py) | Official | NPY versions, descriptor grammar, padding, endianness, field offsets and pickle rule. BSD-3-Clause. | 2026-12-15 |
| [NumPy NPZ reader and writer](https://github.com/numpy/numpy/blob/main/numpy/lib/_npyio_impl.py) and [savez manual](https://numpy.org/doc/stable/reference/generated/numpy.savez.html) | Official | Member names, stored and deflated ZIP entries, and ZIP64 local headers. BSD-3-Clause. | 2026-12-15 |
| [NumPy compatibility fixtures](https://github.com/numpy/numpy/tree/main/numpy/lib/tests/data) | Official | Python 2 and Python 3 object-array fixtures, distributed with NumPy. BSD-3-Clause. | 2026-12-15 |
| [Netron NumPy reader](https://github.com/lutzroeder/netron/blob/main/source/numpy.js) and [Python binary-format reader](https://github.com/lutzroeder/netron/blob/main/source/python.js) | Independent reader | Local checkout `dd82f5d` corroborated magic, version-dependent lengths, and the ZIP member convention. MIT. | 2026-12-04 |

The official sources supply a prose format specification and a reference
implementation. The NPY header is a restricted Python literal, so the
parser uses its own bounded reader. NPZ uses the existing ZIP parser and
extraction layer. There are no schema files to ship.

## Versions

| NPY version | Header length at offset 8 | Header encoding | Verified sample |
| --- | --- | --- | --- |
| 1.0 | 2-byte little-endian unsigned integer | Latin-1 | NumPy 2.3.5 matrix, Python 2 object arrays |
| 2.0 | 4-byte little-endian unsigned integer | Latin-1 | NumPy 2.3.5 aligned record dtype and a header above 65,535 bytes |
| 3.0 | 4-byte little-endian unsigned integer | UTF-8 | NumPy 2.3.5 nested record with a `λ` field |

The format version is independent of the package version. Modern NumPy
writers align the payload to 64 bytes. The public Python 2 files start
the payload at byte 80, consistent with the older 16-byte alignment.
The header length determines the offset in all versions.

## Identification

- NPY starts with `93 4E 55 4D 50 59` and two version bytes. The probe
  returns `MAGIC`, including the version when both bytes are available.
  The `.npy` suffix alone gives `EXTENSION`. An unknown version leaves
  the body opaque.
- NPZ uses ZIP local headers and the central directory. The probe returns
  `STRUCTURE` for a ZIP whose sampled central-directory names all end in
  `.npy`. For an empty ZIP, the `.npz` suffix supplies the distinguishing
  evidence. A ZIP local header and `.npz` suffix give a lower-ranked match
  if the central directory is unreachable. Extra directory reads are capped
  at 64 KiB. The generic ZIP probe remains available when a larger directory
  cannot be sampled.
- Ordinary ZIP, PyTorch ZIP, and standalone pickle fixtures give no NumPy
  match. An individual NPZ entry is checked for NPY magic when opened.

## File map

Offsets are relative to the current extraction. A stored NPZ entry is
a slice of the archive and a deflated entry is a derived extraction.

| Offset | Length | Contents | Evidence |
| --- | --- | --- | --- |
| 0 | 6 | NPY magic | E5 |
| 6 | 2 | Major and minor version | E5 |
| 8 | 2 or 4 | Header length | E5, verified on all three versions |
| 10 or 12 | Header length | Literal dictionary, spaces before final LF, and final LF | E5 |
| End of header | `prod(shape) * itemsize` | Raw array payload | E5 |
| End of header for object dtype | Remaining bytes | Embedded pickle payload, potentially followed by a producer trailer | E5 for the pickle, E3 for a trailing LF in `py2-np0-objarr.npy` |
| End of raw payload | Remaining bytes, if any | Opaque trailer | E4 from the calculated tensor extent |

For NPZ, the ZIP parser walks the local entries. Current NumPy writers
put a ZIP64 extra in each local header and ordinarily use 32-bit sizes in
the central directory for small arrays. The old Python 2 archive uses
regular ZIP local sizes. ZIP methods 0 and 8 store and deflate the NPY
members. The outer parse tree accounts for the ZIP directory and footer
as an opaque range after the last local entry. The container reads the
central directory when it is available for member discovery and validation.

## Structures and tensors

The header dictionary keys are `descr`, `fortran_order`, and `shape`.
Key order is immaterial. The writer emits a Boolean order flag and a tuple
of dimensions. An empty shape represents one scalar. A dimension of zero
represents an empty array. The literal reader accepts a Python 2 long
integer suffix in v1 and v2. It limits the header to 1 MiB, literal depth
to 32, array rank to 64, and offsets and byte lengths to signed 64-bit
coordinates.

A scalar `descr` carries an endian character, kind, and size. Integer,
Boolean, float, and complex types use canonical pparse names when
available. Other scalar types retain their original descriptor, including
the datetime or timedelta unit suffix. Unicode has four bytes per
descriptor character. Structured descriptors contain fields in storage
order. Each field has a name or title/name pair, a descriptor, and an
optional subarray shape. Titles must fit the bounded header literal grammar. Nested records are supported. Explicit void
fields contribute bytes, including unnamed alignment padding. The view
uses NumPy's descriptor conversion to recover field names and offsets.

Raw tensors expose their metadata before their payload is loaded. The
view reconstructs C- and Fortran-order arrays and preserves endianness.
Object descriptors, including those nested inside a record, have a
pickle payload instead of a raw data range. The parser exposes it as a
child extraction. Static inspection stops at the first pickle STOP, so
the legacy trailing LF requires no second pickle. Missing raw bytes,
unsupported dtype payloads, and bytes after a raw tensor have named
ranges in the parse result.

The archive member name supplies the tensor name with the final
`.npy` stripped. A standalone NPY has no stored name. NPZ can represent
named weight collections. The format has no graph, tensor quantization
schema, or mandatory companion files.

## Provenance metadata

The NPY layer records the on-disk format version. NPY has no producer
name, producer version, timestamp, license, or target fields. The NPZ
layer retains ZIP entry metadata. ZIP timestamps and pickle module paths
are producer hints only.

## Samples and test vectors

Run `python -I tests/labs/numpy/write_samples.py /tmp/pparse-numpy` from the
package root with NumPy installed. The script produces these synthetic
NumPy 2.3.5 vectors, prints file and payload SHA-256 values, and compares
raw dtypes, shapes, lengths and data with `numpy.load(allow_pickle=False)`.
The public object fixtures were read using the static pickle parser.

| Sample | Expected layout or evidence | Known structural coverage |
| --- | --- | --- |
| `matrix.npy` | v1, offset 128, 24 bytes, big-endian float32, shape (2, 3), Fortran order (E5) | 93/152 bytes parsed plus 59 padding bytes, 100% mapped |
| `records.npy` | v2, offset 192, 12 bytes, two records with a void pad field and a two-element subarray (E5) | 130/204 parsed plus 74 padding, 100% mapped |
| `unicode.npy` | v3, offset 192, 24 bytes, two records with a UTF-8 field name and nested uint32 field (E5) | 136/216 parsed plus 80 padding, 100% mapped |
| `scalar.npy`, `empty.npy`, `zero_width.npy` | v1 offset 128, raw lengths 8, 0, and 0 (E5) | 100% mapped in each |
| `objects.npy`, `object_record.npy` | v1 offset 128, pickle lengths 152 and 199 (E5) | 100% mapped including padding and the separate pickle extraction |
| `stored.npz`, `deflated.npz` | ZIP64 local entries `layer/weight.npy` and `bias.npy`, decoded sizes 152 and 136 (E5) | Outer local entry coverage 412/550 (74.9%) and 280/418 (67.0%); directory and footer ranges mapped as opaque |
| `empty.npz` | Empty ZIP with 22-byte footer (E5) | Footer mapped as opaque |
| `py2-np0-objarr.npy`, `py2-objarr.npy`, `py2-objarr.npz`, `py3-objarr.npy`, `py3-objarr.npz` | Public NumPy test fixtures, BSD-3-Clause. Protocols 2 and 3. Both standalone Python 2 headers end at byte 80. (E5 layout, E3 static inspection reaches STOP) | Array payload exposed as a separate extraction |

## Open questions

- The ZIP parser traverses local entry records and leaves directory/footer
  decoding in the container layer. NumPy reports that outer range as opaque.
- Third-party custom dtypes depend on their serialized descriptor and
  producer. Raw void fields preserve the bytes without inferring a custom
  numeric interpretation. NumPy may serialize custom dtypes as object
  pickles.
- Headers exceeding the reader cap remain unsupported. The validated
  v2 header exceeds the v1 length limit while fitting the cap.

## Usage

Use `pparse numpy view --print PATH` for NPY metadata or the NPZ member
tree. In a breakpoint use `obj.tensor().as_numpy()` for a standalone
array, `obj.array_names()` for NPZ keys, `obj.tensor("layer/weight")` for
an archive tensor, or `obj.object_pickle()` for static object inspection.
