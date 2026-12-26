# FORMAT: hdf5 (container)

Status: partial   Updated: 2026-12-08
(partial = `thirdparty.pparse.lazy.hdf5` parses old-style files (superblock 0/1, version 1 object headers, symbol-table
groups, compact / contiguous / chunked datasets) and new-style files (superblock 2/3, version 2 object headers, link
messages, dense link and attribute storage, and every chunk index: single chunk, implicit, fixed array, extensible
array, version 2 B-tree). What is located and not parsed is in Parser status. Layouts below were checked on generated
samples against h5py, and on the first 4 KiB of 4 real Keras/TF files)
Blocked: none
Producer(s): the HDF5 library (h5py, Keras, hickle, Caffe, NNabla, MATLAB v7.3, NetCDF-4, JLD2)        Extensions: `.h5 .hdf5 .hd5 .he5 .hkl` (and `.weights.h5`, `.caffemodel.h5`, `.nc`, `.mat`, `.jld2`; none is reliable)        Backlog: TASK-18.1

HDF5 is a container, not a model format. Users: Keras (TASK-41), hickle (TASK-39), Caffe HDF5 snapshots (TASK-23),
NNabla `parameter.h5` (TASK-51), transformers `tf_model.h5`, Flux JLD2. Which of these a file is must be decided from
root attributes by the format on top, never from the extension.

Evidence levels (E0-E5) are those of the ai-artifact-parser skill. "bytes" means checked with `tests/labs/hdf5/explore.py`.

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| https://support.hdfgroup.org/documentation/hdf5/latest/_f_m_t3.html ("HDF5 File Format Specification Version 3.0") and `_f_m_t4.html` ("Version 4.0"), accessed 2026-12-07 through a fetch agent | official (spec) | everything | About the first 200k characters of each page were returned as text, the rest as summaries |
| The same `_f_m_t4.html`, fetched whole on 2026-12-08 (TASK-18.1.3) | official (spec) | sections III.A.2 (version 2 B-tree), III.G (fractal heap), IV.A.3.i (Data Layout index information), Appendix C (chunk indexes), Appendix D.C / D.D (references) read verbatim | Gives every block layout. Does not give the arithmetic of the extensible array (which block holds which elements) or of the doubling table beyond a summary |
| HDF5 library source, github.com/HDFGroup/hdf5 `develop`, accessed 2026-12-08: `H5B2hdr.c`, `H5B2pkg.h`, `H5HFhdr.c`, `H5HFhuge.c`, `H5HFtiny.c`, `H5HFdtable.c`, `H5EA.c`, `H5EAhdr.c`, `H5EApkg.h`, `H5EAiblock.c`, `H5EAsblock.c`, `H5EAdblock.c`, `H5Dearray.c` | official (reference implementation; BSD-style licence) | node capacities and field widths of the version 2 B-tree, heap ID sizes, doubling table, extensible array block sizes and page bitmap, element numbering | Facts only were taken (formulas), no code. Each is confirmed on bytes against h5py unless marked |
| Generated samples, `tests/labs/hdf5/samples/` | bytes | see Samples | h5py 3.16.0, HDF5 library 2.0.0 |
| Netron `source/hdf5.js` (as described in FORMAT-keras.md and FORMAT-hickle.md; not re-read) | RE reader | minimum needed for Keras: superblock 0-3, v1/v2 headers, symbol tables, links, global heap, contiguous and chunked, deflate only | MIT. Rejects a non-zero base address |

## Versions
The file has no single version. Each structure carries its own:

| Structure | Versions | Written by | Samples |
| --- | --- | --- | --- |
| Superblock | 0, 1 | default (`libver="earliest"`); all 4 real files | earliest*, compact, userblock |
| Superblock | 2, 3 | `libver` v18 / v110 and later | v110*, latest*, paged, tracked |
| Object header | 1 (no signature) / 2 (`OHDR`) | follows the superblock choice | both |
| Group storage | symbol table (`TREE`+`HEAP`+`SNOD`) / link messages / dense (`FRHP`+`BTHD`) | old / new, small / new, more than 8 links | all three |
| Data Layout message | 1, 2 (HDF5 <= 1.6, not seen), 3, 4 (1.10+), 5 (2.0, filtered chunks only) | | 3, 4, 5 seen |
| Datatype message | 1-3, 4 (new references), 5 (complex) | | only 1 seen |

A file with superblock 0 can still hold new-style groups: adding an external link converts the group
(`earliest-extlink.h5`: v1 object header with Link Info and Link messages; the old `TREE`/`HEAP`/`SNOD` stay in the
file unreferenced). E4, bytes.

## Samples
Generated with `tests/labs/hdf5/gen.py` (h5py; public-domain content). sha256 prefix, size:

| File | sha256 | Size | What it covers |
| --- | --- | --- | --- |
| `earliest.h5` | 2a6bb9521320 | 27,552 | superblock 0; nested symbol-table groups; attributes (vlen string, fixed string, string array, int array); contiguous, chunked, gzip+shuffle+fletcher32, scalar, empty, unallocated, vlen strings, enum, compound, f16, big-endian f8, object reference, resizable; soft and hard links |
| `earliest-many.h5` | 9c157306b4d8 | 151,136 | the same plus a group of 300 datasets (multi-level group B-tree) and 40 attributes |
| `earliest-extlink.h5` | 166b5b7201f3 | 2,072 | superblock 0 with a converted new-style root group |
| `compact.h5` | 18cc3f149780 | 1,416 | compact layout; 100% of bytes mapped |
| `userblock.h5` | 1dc8fbf020d8 | 2,584 | 512-byte user block, base address 512 |
| `v110.h5`, `latest.h5` | 462a487bc039, f9586e68a0c4 | 17,780 / 17,936 | superblock 3, v2 headers, dense root links, layout 4 (fixed array, extensible array); `latest` has layout 5 |
| `v110-many.h5`, `latest-many.h5` | 1ea7113578b7, cea40a510658 | ~195 KB | dense links with a depth 1 v2 B-tree (300 links), dense attributes, an 80 KB attribute (huge fractal-heap object), indirect heap blocks |
| `deep-v110.h5`, `deep-latest.h5` (`gen.py OUT phase3`; the two are byte-identical) | 3d6ec2d41fc7 | 853,448 | 3000 soft links with 205-character names: link name tree of depth 2, nested indirect heap blocks; 802 attributes: attribute name tree of depth 2; huge attributes of 80 KB and 4.4 KB; a creation-order tracked group of 40 links and attributes |
| `earray-v110.h5`, `earray-latest.h5` | 5e856c66c90c, 679c52ef8b95 | ~101 KB | extensible array chunk indexes: 3000 chunks (data blocks and super blocks), a sparse dataset with chunks at elements 131,100 and 139,000 (paged data blocks, pages not written), filtered elements, a 2-D dataset whose unlimited dimension is the second |
| `btree2-v110.h5`, `btree2-latest.h5` | 7a3641bc7191, 5ce21f783c13 | ~370 KB | version 2 B-tree chunk indexes: 10,000 chunks (depth 2), 400 filtered chunks |
| `paged.h5` | b42e9b100d0d | 8,192 | superblock extension, paged file space |
| `tracked.h5` | 1dfbc0da6132 | 9,810 | creation-order tracking (second v2 B-tree) |

Real files, first 4,096 bytes only (`../../tests/labs/model_tops/fmts/{keras,tensorflow}/*.h5`): all four are superblock 0,
8-byte offsets and lengths, root object header at 96. No whole real file is local.

Unit-test fixtures: `tests/data/hdf5/` holds `compact`, `earliest`, `earliest-many` (150 datasets, 94 KB),
`userblock`, `earliest-extlink`, `latest` and `v110` (the samples above), the new-style fixtures below, and
`oracle.json` (what h5py reads from them: objects, links, attributes, shapes, datatypes, chunk tables, sha256 of each
dataset). They are written by `tests/labs/hdf5/fixtures.py`, which needs h5py; the tests do not. The script never
rewrites a fixture that exists.

| Fixture | sha256 | Size | What it covers |
| --- | --- | --- | --- |
| `new-v110.h5`, `new-latest.h5` | ce66330fa282, f4770ceb4eaf | 39,776 / 39,814 | superblock 3; a root and groups of at most 8 links (compact link storage); header continuation blocks (`OCHK`); soft, hard and external links; chunk indexes: single, filtered single, implicit, fixed array, filtered fixed array, paged fixed array (1500 chunks), fixed array with chunks never written, fixed array sized by a larger maximum shape; and, not parsed: a group of 10 links (dense), an object of 10 attributes (dense), an extensible array and a version 2 B-tree chunk index |
| `new-v18.h5` | 3ed794a67a25 | 44,134 | the same content with `libver=v108`: superblock 2, version 2 headers, Data Layout 3 (chunk B-tree v1) |
| `times.h5` | f20ed3163a63 | 2,072 | header times (flags 0x20) and creation order in message headers (flags 0x04) |
| `paged.h5` | 7e81d388cd16 | 8,192 | superblock extension, paged file space (regenerated: not the bytes of the lab sample) |
| `dense-v110.h5`, `dense-latest.h5` | b9eb57edd79e, d404afc2c9bd | 86,257 / 86,961 | 1200 hard links to one dataset (link name tree of depth 2, an indirect heap block); a creation-order tracked group of 14 links (soft, external, hard) and 12 attributes (the two creation-order trees); 44 attributes on one object, one of 4.4 KB (a huge heap object); extensible arrays of 600 chunks (data and super blocks), filtered, sparse, and with the unlimited dimension second; version 2 B-tree chunk indexes of 225 chunks (depth 1) and of 16 filtered chunks |

The lab samples have their own `tests/labs/hdf5/samples/oracle.json` (`fixtures.py DIR --lab`); the unit tests compare
them when they are there and skip when they are not.

## Schema and family
- Schema: none; the spec is prose and tables. Nothing to ship.
- Netron reader: yes (`source/hdf5.js`, experimental).
- Family: none of the catalog rows. Closest in shape: `lazy/flatbuffers` (structures found by offset, children not
  required) and `lazy/om` (table -> unloaded regions).

## Identification
- Signature `89 48 44 46 0d 0a 1a 0a` at offset 0, or at 512, 1024, 2048, ... (each double the last) when the file
  starts with a user block. E5 (spec), bytes (`userblock.h5`: signature at 512).
- Structural checks in the head: superblock version <= 3; size of offsets and of lengths in {2, 4, 8}; superblock
  0/1: offset 9-12 version bytes are 0; signature offset <= end-of-file address <= file size (equal to the file size
  in every sample); superblock 2/3: Jenkins lookup3 checksum over its first 44 bytes (with 8-byte offsets) matches.
  E3, bytes.
- Base address: in every sample it equals the signature offset (`userblock.h5`: both 512). Addresses in the file are
  relative to it. The spec says a reader uses the signature offset when the two differ; the parser does.
- The end-of-file address is the exception: it counts from the start of the file (`userblock.h5`: 2584, the file
  size, with base address 512). E3, bytes.
- Distinguish from: HDF4 (`0e 03 13 01`, also `.hdf`), NetCDF classic (`CDF\x01`), MATLAB v5 `.mat` (text header;
  v7.3 files are HDF5 with a 512-byte user block).
- Probe design: `STRUCTURE` when the signature is found and the checks pass, reason `"HDF5 superblock vN"`; `MAGIC`
  when only the signature is at offset 0 (damaged superblock); `EXTENSION` for `.h5 .hdf5 .hd5 .he5` alone. Formats
  on top (keras, hickle) will `supersede` it.

## File map
There is no fixed order after the superblock. Everything is found by address from the root object header. Free space
between structures is common (zero-filled in all samples, 1-5% of the file).

| Offset | Length | Name | Evidence | Notes |
| --- | --- | --- | --- | --- |
| 0 | 0 or 512 x 2^n | user block | E5, bytes | opaque; MATLAB puts a text header here |
| base | 56 / 60 (v0 / v1 prefix) + 40, or 48 (v2/v3) with 8-byte offsets | superblock | E4 | |
| by address | varies | object headers, B-trees, heaps, data | E4 | see Structures |
| gaps | | unknown | | every gap is reported as an opaque region named `unknown`, whatever its bytes are (zero in most samples; free-space structures and the superblock extension where they hold data) |

Coverage of each sample by the parser is in Parser status.

## Structures
Little-endian throughout. O = size of offsets, L = size of lengths (both 8 in every sample). An undefined address is
all `ff`. All checksums are Jenkins lookup3 (seed 0) over the structure up to the checksum field: 28 of 28 verified on
`latest.h5` (superblock, `OHDR`/`OCHK`, `FRHP`, `FHDB`, `BTHD`, `BTLF`, `FAHD`, `FADB`, `EAHD`). The link-name hash in
v2 B-tree records is lookup3 of the name (16 of 16 verified).

### Superblock 0 / 1 (E4, bytes)
signature 8; version 1; free-space version 1; root-entry version 1; reserved 1; shared-header version 1; O 1; L 1;
reserved 1; group leaf K u16 (4 in samples); group internal K u16 (16); consistency flags u32; v1 only: chunk B-tree K
u16 + reserved u16; base address O; free-space address O; end-of-file address O; driver-info address O; root symbol
table entry (below, 16 + 2xO... i.e. 40 bytes with O=8).

### Superblock 2 / 3 (E4, bytes)
signature 8; version 1; O 1; L 1; flags 1; base address O; superblock extension address O (an object header);
end-of-file address O; root object header address O; checksum u32.

### Symbol table entry (40 bytes with O=8) (E4)
name offset O (into the local heap); object header address O; cache type u32; reserved u32; scratch 16.
Cache type 1: scratch = B-tree address O, heap address O. Cache type 2 (soft link): scratch = u32 offset of the target
path in the local heap; the header address is undefined.

### Object header v1 (E4)
version 1 (=1); reserved 1; message count u16; reference count u32; header size u32; pad to 8 (4 bytes). Then
messages: type u16; size u16; flags u8; reserved 3; body (size is a multiple of 8). A Continuation message (0x10:
address O, length L) adds a block of messages elsewhere; the message count covers all blocks.

### Object header v2 (E4, bytes)
`OHDR`; version 1 (=2); flags 1; if flags bit 5: four u32 times (access, modification, change, birth; seen in
`times.h5`); if bit 4: u16 max compact, u16 min dense attributes (not seen); size of chunk 0 (1/2/4/8 bytes by flags
bits 0-1); messages; gap; checksum u32. Message: type u8; size u16; flags u8; creation order u16 only if header flags
bit 2 (seen); body (no padding). There is no message count: messages run to the end of the chunk, and what is left
when fewer bytes than a message header remain is the gap. Continuation blocks start `OCHK` and end with a checksum;
the continuation length includes both. A block may hold a Continuation message to a further block (the root of
`new-latest.h5` chains six).

### Header messages
| Type | Name | Layout | Evidence |
| --- | --- | --- | --- |
| 0x00 | NIL | padding | bytes |
| 0x01 | Dataspace | v1: version, rank, flags, 5 reserved, rank x L dims, [rank x L max dims if flags&1]. v2: version, rank, flags, type (0 scalar, 1 simple, 2 null), dims, [max dims] | bytes |
| 0x02 | Link Info | version, flags, [u64 max creation index if flags&1], fractal heap address O, name B-tree address O, [order B-tree address O if flags&2] | bytes |
| 0x03 | Datatype | class+version byte (class low 4 bits), 3 flag bytes, u32 size, properties. Classes: 0 fixed, 1 float, 2 time, 3 string, 4 bitfield, 5 opaque, 6 compound, 7 reference, 8 enum, 9 vlen, 10 array, 11 complex (HDF5 2.0) | header bytes E4; properties per class from the spec |
| 0x04 / 0x05 | Fill Value (old / new) | new: v1-2 version, alloc time, write time, defined, [u32 size, value]; v3 version, flags, [u32 size, value if flags&0x20] | header bytes; not decoded further |
| 0x06 | Link | version (1), flags, [type u8 if flags&8], [creation order u64 if flags&4], [charset u8 if flags&16], name length (1/2/4/8 bytes by flags bits 0-1), name, then: hard = address O; soft (1) = u16 length + path; external (64) = u16 length, 1 flag byte, file name NUL, object path NUL | bytes |
| 0x07 | External Data Files | not seen | spec |
| 0x08 | Data Layout | see below | bytes |
| 0x0a | Group Info | ignore | |
| 0x0b | Filter Pipeline | v1: version, count, 6 reserved; per filter: id u16, name length u16, flags u16, client-value count u16, name (padded to 8), u32 values, 4 pad bytes if the count is odd. v2: version, count; per filter: id u16, [name length u16 only if id >= 256], flags u16, count u16, name, values; no padding | bytes (both) |
| 0x0c | Attribute | v1: version, reserved, name size u16, datatype size u16, dataspace size u16, then name, datatype, dataspace each padded to 8, then data. v2: flags byte in place of reserved, no padding. v3: as v2 plus a charset byte after the sizes | bytes (v1, v3) |
| 0x10 | Continuation | address O, length L | bytes |
| 0x11 | Symbol Table | B-tree address O, local heap address O | bytes |
| 0x12 | Modification Time | version, 3 reserved, u32 seconds | bytes |
| 0x13 | B-tree K Values | not seen (only written for non-default K) | spec |
| 0x15 | Attribute Info | version, flags, [u16 max creation index if flags&1], fractal heap address O, name B-tree address O, [order B-tree address O if flags&2] | bytes |
| 0x16 | Reference Count | version, u32 | bytes |
| 0x0f, 0x14, 0x17, 0x18 | Shared Message Table, Driver Info, File Space Info, Cache Image | not parsed | spec |

A message with flags bit 1 set is shared: its body is a reference to the real message elsewhere. Not seen in the
samples (committed datatypes and SOHM tables would produce it).

### Data Layout message (E4, bytes for v3, v4, v5)
- v3: version; class (0 compact, 1 contiguous, 2 chunked).
  - compact: u16 size, data inline.
  - contiguous: address O, size L. Address undefined = no data stored (empty or never written).
  - chunked: rank u8 (dataset rank + 1); chunk B-tree address O; rank x u32 chunk dims (the last is the element size).
- v4 / v5 chunked: version; class; flags; rank; dim width u8 (bytes per dimension); rank x dims (the last is the
  element size); index type u8; index info; address O. Index info: 1 single chunk: [filtered size L, filter mask u32,
  only if flags&2] (bytes: `single_gz`, 649 stored bytes; L is 8 bytes in version 5 as well); 2 implicit: none;
  3 fixed array: page bits u8; 4 extensible array: 5 bytes; 5 v2 B-tree: node size u32, split %, merge %.
- Flags bit 0: partial chunks at the edge are not filtered (spec / library; h5py cannot set it, so no sample).
- v1 / v2: older fixed form (rank, class, address, dims). Not seen; from the spec.
- Class 3 (virtual): not supported.

### Group, old style (E4, bytes; 300-entry group walked)
- Local heap `HEAP`: version 1, 3 reserved, data size L, free-list offset L, data address O. Names are
  NUL-terminated strings in the data segment.
- B-tree v1 node `TREE`: type u8 (0 group, 1 chunk), level u8, entries used u16, left sibling O, right sibling O,
  then keys and children alternating (entries+1 keys). Node size is fixed by K: (2K+1) keys and 2K children.
  Group key: L bytes (heap offset). Level 0 children are symbol table nodes.
- Symbol table node `SNOD`: version 1, reserved 1, symbol count u16, then 2 x leaf-K entries.

### Chunk B-tree v1 (E4, bytes)
Key: chunk size u32 (stored bytes), filter mask u32, rank x u64 offsets (in elements; the last is 0). Child: chunk
address O. K is 32 unless the superblock (v1) or a K Values message says otherwise; the coverage tiling confirms 32
on the samples.

### Global heap (E4 for the header, E3 for objects)
`GCOL`, version 1, 3 reserved, collection size L (4096 in samples). Objects: index u16, reference count u16, 4
reserved, size L, data padded to 8. Index 0 is free space and ends the list.
A variable-length element in a dataset or attribute is 16 bytes: u32 length, collection address O, u32 object index.
Both vlen-string attributes of `earliest.h5` resolve to `GCOL` at 2048, indices 1 and 2.

### Version 2 B-tree (E4, bytes; depth 2 walked for links, attributes and chunks)
- Header `BTHD` (22 + O + L bytes): version (0), type u8, node size u32, record size u16, depth u16, split %, merge %,
  root address O, root record count u16, total records L, checksum.
- Leaf `BTLF`: version, type, records, checksum. Internal `BTIN`: version, type, R records, then R + 1 child pointers,
  checksum. A node has room for `node size` bytes; what is past its checksum is not used.
- Child pointer: address O; records in the child, N bytes; total records in and below the child, C bytes, only in
  nodes of level 2 and up.
- Capacities (source `H5B2hdr.c`; confirmed by walking depth 2 trees): a leaf holds (node size - 10) // record size
  records. N is the number of bytes needed for that leaf capacity, and is the same at every level. For level u >= 1:
  pointer size P = O + N + C(u-1), with C(0) = 0; capacity(u) = (node size - 10 - P) // (record size + P);
  total(u) = (capacity(u) + 1) x total(u-1) + capacity(u); C(u) = bytes needed for total(u). "Bytes needed for v" is
  (bits of v - 1) // 8 + 1. With 512-byte nodes and 11-byte records: 45, 24, 22 records at levels 0, 1, 2; N = 1, C(1) = 2.
- The record count of a node is not in the node: it is in the header (root) or in the parent's pointer.
- Record types (E5 spec; bytes for 1, 5, 6, 8, 9, 10, 11):

| Type | Use | Record |
| --- | --- | --- |
| 1 | huge heap objects, found by number | address O, length L, number L |
| 2 | the same in a filtered heap (not seen) | address O, length L, mask u32, memory size L, number L |
| 3 / 4 | huge heap objects whose ID holds the address (not seen) | address O, length L [, mask u32, memory size L] |
| 5 | link names | hash u32 (lookup3 of the name), 7-byte heap ID |
| 6 | link creation order | order u64, 7-byte heap ID |
| 7 | shared messages (not parsed) | |
| 8 | attribute names | 8-byte heap ID, message flags u8, creation order u32, hash u32 |
| 9 | attribute creation order | 8-byte heap ID, message flags u8, creation order u32 |
| 10 | chunks | address O, rank x u64 scaled offsets (rank = the dataset's; no element-size dimension) |
| 11 | filtered chunks | address O, stored size, mask u32, rank x u64 scaled offsets |

  A scaled offset times the chunk dimension is the chunk's offset in elements. The stored-size field of type 11 is
  O bytes in layout 5 and "one byte more than the unfiltered chunk size needs, at most 8" in layout 4 (`dense-v110.h5`
  `/idx/bt2_gz`: 3 bytes, record 31; `dense-latest.h5`: 8 bytes, record 36); the parser takes it from the record size.

### Fractal heap (E4, bytes: managed and huge objects, direct, indirect and nested indirect blocks)
- Header `FRHP` (26 + 12 x L + 3 x O bytes, more when filtered): version, heap ID length u16, filter information
  length u16, flags u8 (bit 1: direct blocks have a checksum), maximum managed object size u32, next huge object
  number L, address of the huge-object B-tree O, free space L, free-space manager address O, managed space L,
  allocated managed space L, allocation iterator offset L, managed objects L, huge objects size L and count L, tiny
  objects size L and count L, table width u16, starting block size L, maximum direct block size L, maximum heap size
  u16 (bits), starting rows u16, root block address O, current rows of the root indirect block u16, [filtered root
  block size L, filter mask u32, filter pipeline message], checksum.
- Doubling table: an indirect block is rows of `table width` entries. Blocks of rows 0 and 1 are the starting block
  size; each later row doubles. Rows below log2(max direct) - log2(start) + 2 hold direct blocks, later rows hold
  indirect blocks. The heap offset of row r inside its indirect block is 0 for r = 0, else start x width x 2^(r-1).
  A child indirect block that stands for a block of size S has log2(S) - log2(start) - log2(width) + 1 rows; the
  root indirect block has `current rows` rows. Current rows 0: the root address is one direct block of the starting
  size. (Spec summary plus `H5HFdtable.c`; bytes: `deep-*.h5` has a nested indirect block and its 3000 links resolve.)
- Indirect block `FHIB`: version, heap header address O, block offset (ceil(heap bits / 8) bytes), one address O per
  entry (plus filtered size L and mask u32 for direct-block entries of a filtered heap), checksum.
- Direct block `FHDB`: version, heap header address O, block offset, [checksum, if header flags bit 1: over the whole
  block with this field zero], objects. A heap offset counts from the start of the block, header included.
- Heap ID, first byte: bits 6-7 version (0), bits 4-5 type.
  - 0 managed: offset (ceil(heap bits / 8) bytes), length (min(bytes for log2(max direct) bits, bytes needed for the
    maximum managed object size) bytes). E3: every link name hashes to its record.
  - 1 huge: when the ID has room (ID length - 1 >= O + L): address O, length L. Else the object's number, in
    min(ID length - 1, 8) bytes: the last field of a type 1 record in the heap's huge-object B-tree. Bytes: the
    4.4 KB and 80 KB attributes (attribute IDs are 8 bytes, so always by number).
  - 2 tiny: the object is in the ID. ID length - 1 <= 17: length - 1 in bits 0-3, data from byte 1. Longer IDs:
    a 12-bit length - 1 (bits 0-3 the high part, the next byte the low part), data from byte 2. From the spec and
    `H5HFtiny.c` only: no file holds one for a link or an attribute, whose messages are longer than their IDs.
- Link heaps have 7-byte IDs, attribute heaps 8-byte IDs (the record types fix it).
- A filtered heap (filter information length > 0: its direct blocks are compressed) was not produced.

### Dense storage (E4, bytes)
A Link Info or Attribute Info message with a defined heap address. The heap objects are whole Link or Attribute
messages (the same bytes as in an object header, without the message header). The name B-tree (type 5 or 8) has one
record per message; the creation-order B-tree (type 6 or 9) is there when the message flags track creation order.
Record order is by name hash, so the links of a dense group do not come out in name order. A group gets dense
storage above 8 links, an object above 8 attributes (the defaults of the library).

### Chunk indexes of layout 4 / 5 (E4, bytes, each against h5py's chunk list)
- Fixed array `FAHD`: version, client (0 plain, 1 filtered), entry size u8, page bits u8, entry count L, data block
  address O, checksum. `FADB`: version, client, header address O, entries, checksum. Entry: address O; filtered:
  address O, chunk size, mask u32. The chunk-size width is entry size - O - 4: 3 bytes in layout 4 (`v110.h5`,
  entry 15), O bytes in layout 5 (`latest.h5`, entry 20).
- Entries are in row-major order of the chunk grid. The grid is that of the maximum shape (`grown`: shape 10, maximum
  20, chunks of 4: 5 entries, 3 stored). An entry with the undefined address is a chunk that was never written
  (`sparse`: 1 of 4 stored); a reader gives the fill value for it. E3, against h5py's chunk list.
- Paged fixed array (entry count > 2^page bits; bytes, `paged`: 1500 one-byte chunks, page bits 10): `FADB` holds
  version, client, header address O, a bitmap of ceil(pages / 8) bytes (most significant bit first; set = the page is
  written) and a checksum, 19 bytes here. The pages follow: each has room for 2^page bits entries and then a checksum;
  the last page holds only the remaining entries, with its checksum right after them. Both page checksums and the
  prefix checksum verify. Whether a page whose bit is clear still takes up its place was not produced (the parser
  assumes it does, as the HDF5 library computes page addresses).
- Single chunk (type 1): the address in the message is the chunk; its stored size is the filtered size, or the chunk
  dimensions times the element size. Implicit (type 2): chunks of full size one after another from the address, in
  row-major order of the grid; written for early allocation without filters. Both E3, against h5py's chunk list.
- Extensible array (type 4; one unlimited dimension). The five parameters are in the layout message (max bits, index
  elements, min pointers, min elements, page bits) and in the header; h5py always writes 32, 4, 4, 16, 10.
  - `EAHD` (16 + 6 x L + O = 72 bytes): version, client, element size u8, max bits u8, index block elements u8, min
    data block elements u8, min data block pointers u8, page bits u8, six L counters, index block address O, checksum.
    (The header's parameter order differs from the layout message's.)
  - Elements are numbered from 0. The first `index elements` are in the index block. The rest are in data blocks,
    grouped in super blocks: super block u (from 0) has 2^(u // 2) data blocks of 2^((u + 1) // 2) x min elements
    each, so (2^u - 1) x min elements come before it. There are 1 + max bits - log2(min elements) super blocks.
  - Index block `EAIB`: version, client, header address O, the index elements, then 2 x (min pointers - 1) data block
    addresses (the data blocks of the first 2 x log2(min pointers) super blocks, which have no block of their own),
    then the addresses of the other super blocks, checksum. 298 bytes with the default parameters.
  - Super block `EASB`: version, client, header address O, block offset (ceil(max bits / 8) bytes), [page bits],
    data block addresses, checksum.
  - Data block `EADB`: version, client, header address O, block offset, then the elements and a checksum; or, when it
    has more than 2^page bits elements, a checksum and then pages of 2^page bits elements, each followed by a checksum.
  - Page bits of a super block: only when its data blocks are paged. One run of bits for all its data blocks, most
    significant bit first: bit (data block x pages per block + page) is set when the page is written. The field is
    blocks x ceil(pages per block / 8) bytes. Bytes: `earray-*.h5` `/sparse`, super block 13 (64 blocks of 2 pages):
    bits 0 and 7 set for the pages of elements 131,100 and 139,000; `H5EA.c` agrees. A page that is not written
    still has its place after the data block; its bytes are not read.
  - Element: address O; filtered: address O, chunk size, mask u32 (width from the element size: 14 in layout 4 for
    200-byte chunks, 20 in layout 5).
  - The element number of a chunk is its row-major chunk number with the unlimited dimension counted first
    (`H5Dearray.c`, "swizzled" coordinates). Bytes: `/idx/ea_last` (shape 3 x 10, unlimited second) reads to the
    oracle's sha256 with this numbering. h5py's `get_chunk_info` gives offsets past the shape for this dataset, so
    the chunk offsets of such a dataset cannot be compared with h5py, only where the chunks are and the data.
- Version 2 B-tree (type 5; more than one unlimited dimension): records of type 10, or 11 when filtered; see above.

### References (spec only, Appendix D; not parsed further)
Datatype class 7, versions below 4: flags bits 0-3 = 0 object reference (the element is an address O), 1 region
reference (the element is a global heap ID). Version 4: type 2 with an encoding version in bits 4-7; the element is
a reference header (type 2 object, 3 region, 4 attribute; flags bit 0 = external file) and either the reference
block itself (token size, token: an object reference inside the file) or a blob size u32 and a global heap ID.
The parser keeps the class and, for versions below 4, the kind; values stay raw bytes.

## Parser status
`thirdparty.pparse.lazy.hdf5` (TASK-18.1.1, TASK-18.1.2), view `thirdparty.pparse.view.hdf5:Hdf5`, CLI `pparse hdf5 view`.
The value layout is in the package docstring.

| Structure | State |
| --- | --- |
| Superblock 0-3, signature after a user block | parsed; the checksum of versions 2 and 3 is verified |
| Object header v1, continuation blocks | parsed; every message is listed as `[type, flags, address, length]` |
| Object header v2 (`OHDR`), continuation blocks (`OCHK`) | parsed; both checksums verified; times kept; at most 65,536 messages are read from one header |
| Link message (hard, soft, external), also in a version 1 header | parsed. A user-defined link type is `{"type": n}` and reported |
| Link Info, Attribute Info | parsed. With a heap address the links or attributes are read from dense storage (below) |
| Symbol-table groups (`HEAP`, `TREE`, `SNOD`), soft links | parsed |
| Dataspace 1-2, datatype 1-3, fill value, filter pipeline 1-2 | parsed |
| Data Layout 3; compact and contiguous of 4/5 | parsed; data stays unloaded |
| Chunk B-tree v1 | parsed; one unloaded node per chunk |
| Data Layout 4/5 chunked: single chunk, implicit, fixed array (paged or not, filtered or not) | parsed; one unloaded node per stored chunk; `FAHD`, `FADB` and page checksums verified. An implicit index of more than 1,048,576 chunks is not expanded, and all implicit indexes of a file together get at most 4,194,304 chunk nodes (a problem on the dataset) |
| Datatype versions 4 and 5 | decoded as version 3 for the classes it has (`latest.h5` writes compound and enumeration as version 5). The complex class and the new reference types are not decoded |
| Attributes 1-3, global heap | parsed; values decoded for integers, floats, strings, integer enumerations and arrays of these |
| deflate, shuffle, fletcher32 | decoded by the view on `read()`; fletcher32 checked. Confirmed on `earliest.h5` `/gz` (sha256 equal to h5py's) |
| Dense link and attribute storage | parsed (TASK-18.1.3): the fractal heap (`FRHP`, `FHIB`, `FHDB`; managed, tiny and huge objects), the huge-object B-tree, the name B-tree (record types 5, 8) and, for its blocks and record count, the creation-order B-tree (6, 9). Each heap object goes through the code of the Link or Attribute message, so dense and compact storage give the same value. All checksums are verified. An attribute message longer than `defer_bytes` keeps `{"dtype", "shape", "raw": unloaded node}`; `Hdf5.attrs()` decodes it |
| Filtered fractal heap; an attribute record flagged as shared | reported (no sample): the message and the heap and B-tree headers, or the record |
| External Data Files message | reported with its byte range |
| Shared messages (flag bit 1), so datasets of a committed datatype | reported; the dataset then has no datatype and cannot be read |
| Data Layout 1 and 2 | reported. Not coded from the spec: no sample, and the spec text was read as a summary |
| Data Layout 4/5 chunked: extensible array, version 2 B-tree | parsed (TASK-18.1.3): `EAHD`, `EAIB`, `EASB`, `EADB` and pages; B-tree records 10 and 11; one unloaded node per stored chunk; all checksums verified |
| Data Layout 4/5 with flags bit 0 and a filter pipeline | reported (no sample): the layout message and the index header |
| Virtual storage, other filters | reported |
| Superblock extension, driver information, free-space structures | reported by address, or left as gaps |

A checksum that does not match is a problem on the node whose structure it is (`ctx().problems`); the structure is
still read. One chunk index belongs to one dataset: a second dataset naming it gets a problem and no data. Every
heap block, B-tree node and array block is read once: a second reference to it (a cycle, a shared block) is a problem
and is not followed. Limits on what a file may claim: B-tree depth 16 and node size 16 MiB, 66 rows in a heap
indirect block, a heap ID length equal to the record type's (7 or 8), and every count checked against the bytes the
file has before anything is made. An address is refused when it is past the end-of-file address, or past 2^62 when
that address is missing or damaged.

A link's object is parsed while its group may still be reading later header blocks, so which of several hard links
to one object holds the node depends on reading order (in `dense-latest.h5` the dataset `/target` is held by
`/many/l0266`, and the root's link is the `hard` form). The view resolves every path to the one node.
Known gap: a load with a depth limit (`RecursionControl`) parses the groups in another order, so another link may
hold the node (with `max_depth=1` the root holds `/target`). The objects, values and paths are the same; the shape
of the tree is not, which the load-limit contract of TASK-85 asks for (`test_load_limits.py`, marked as an expected
failure for `hdf5-dense`). Only files where one object has hard links from several groups are affected.

Confirmed against h5py (`oracle.json`): every object, link, attribute value, shape, datatype class / size / order /
sign, chunk table and dataset sha256, on all 14 fixtures and all 17 lab samples, from the root, with no problem and
nothing unsupported except the superblock extension of `paged.h5`. Objects are compared by address (see above), and
the chunks of an extensible array with a later unlimited dimension by where they are (h5py's offsets are wrong
there). The first 4 KiB of the four real Keras / TensorFlow files give a partial tree (root attributes
`keras_version`, `backend`, or the links `layers`, `vars`) and then wait for more data.

Not confirmed on bytes, decoded from the spec or the library source: fill value versions 1 and 3, datatype versions
2 and 3, the time, bitfield, opaque and array classes, attribute version 2, offsets or lengths that are not 8 bytes,
superblock 1, object header v2 with flags bit 4, user-defined link types, a fixed array page that is not written,
tiny heap objects, huge heap objects whose ID holds the address (B-tree types 3 and 4), heap direct blocks with a
checksum (flags bit 1 is clear in every sample).

Coverage (`Hdf5.coverage()`): bytes in located structures and data ranges. The rest of each file is reported by
`Hdf5.gap_regions()` as `opaque` regions named `unknown`, in the decision-1 shape. A gap is never counted as parsed
and never classed as padding: nothing located says what it is, and a later parser version may find a structure
there. Each region carries `zero`, an observation of its bytes now. The regions are computed by the view, not stored
in the tree: a gap is only known once every object is loaded. On every sample below, located bytes + unknown bytes =
file size (tests `test_every_byte_is_located_or_reported_as_unknown`, `test_lab_samples_match_the_oracle`).

| Sample | Size | Located | % | Unknown regions | Unknown bytes (all zero now / holding data) |
| --- | --- | --- | --- | --- | --- |
| fixture `compact.h5` | 1,416 | 1,416 | 100.0 | 0 | 0 |
| fixture `dense-latest.h5` | 86,961 | 86,348 | 99.3 | 12 | 613 (85 / 528) |
| fixture `dense-v110.h5` | 86,257 | 85,652 | 99.3 | 12 | 605 (77 / 528) |
| fixture and lab `earliest-extlink.h5` | 2,072 | 536 | 25.9 | 3 | 1,536 (544 / 992) |
| fixture `earliest-many.h5` | 94,160 | 93,791 | 99.6 | 7 | 369 (369 / 0) |
| fixture and lab `earliest.h5` | 27,552 | 26,359 | 95.7 | 5 | 1,193 (1,193 / 0) |
| fixture and lab `latest.h5` | 17,936 | 16,892 | 94.2 | 11 | 1,044 (915 / 129) |
| fixture `new-latest.h5` | 39,814 | 39,045 | 98.1 | 9 | 769 (511 / 258) |
| fixture `new-v110.h5` | 39,776 | 39,025 | 98.1 | 9 | 751 (493 / 258) |
| fixture `new-v18.h5` | 44,134 | 43,164 | 97.8 | 9 | 970 (712 / 258) |
| fixture and lab `paged.h5` | 8,192 | 471 | 5.7 | 3 | 7,721 (4,072 / 3,649) |
| fixture `times.h5` | 2,072 | 547 | 26.4 | 1 | 1,525 (1,525 / 0) |
| fixture and lab `userblock.h5` | 2,584 | 1,936 | 74.9 | 1 | 648 (648 / 0) |
| fixture and lab `v110.h5` | 17,780 | 16,872 | 94.9 | 9 | 908 (779 / 129) |
| lab `btree2-latest.h5` | 371,070 | 369,741 | 99.6 | 2 | 1,329 (1,329 / 0) |
| lab `btree2-v110.h5` | 369,022 | 367,693 | 99.6 | 2 | 1,329 (1,329 / 0) |
| lab `deep-latest.h5`, `deep-v110.h5` | 853,448 | 850,366 | 99.6 | 8 | 3,082 (2,090 / 992) |
| lab `earliest-many.h5` | 151,136 | 149,303 | 98.8 | 9 | 1,833 (1,833 / 0) |
| lab `earray-latest.h5` | 102,381 | 84,720 | 82.7 | 10 | 17,661 (17,661 / 0) |
| lab `earray-v110.h5` | 100,387 | 82,104 | 81.8 | 9 | 18,283 (18,283 / 0) |
| lab `latest-many.h5` | 195,788 | 193,805 | 99.0 | 16 | 1,983 (1,566 / 417) |
| lab `tracked.h5` | 9,810 | 7,708 | 78.6 | 4 | 2,102 (1,904 / 198) |
| lab `v110-many.h5` | 195,670 | 193,785 | 99.0 | 14 | 1,885 (1,467 / 418) |

Known to be inside the unknown regions, and not parsed: the superblock extension and free-space structures (`FSHD`,
`FSSE`) of new-style files, the old `TREE` / `HEAP` / `SNOD` of a converted group (`earliest-extlink.h5`), and the
pages of an extensible array data block that were never written (`earray-*.h5`).

## Tensors
A dataset is an object header with Dataspace, Datatype and Data Layout messages (plus Filter Pipeline, Fill Value,
attributes). Shape from the dataspace, dtype from the datatype, bytes from the layout:
- contiguous: one range (address, size). size = element count x element size (checked on all samples: E3).
- compact: bytes inside the header.
- chunked: one stored range per chunk, with its grid offset, stored size and filter mask. Chunks at the edge are
  full size. Filters apply in pipeline order when writing, reverse when reading; a set bit n in the mask means
  filter n was skipped for that chunk. Filter ids: 1 deflate (zlib stream), 2 shuffle, 3 fletcher32 (4 trailing
  bytes), 4 szip, 5 nbit, 6 scaleoffset; third-party ids are 256 and up (32000 LZF and 32001 Blosc are well known; not
  in the spec text read).
- dtype mapping to the registry (decision-2): fixed-point by size/sign/byte order (I8..U64), float by size (F16, F32,
  F64; BF16 is marked by Keras with an attribute, not by HDF5), strings, bool as an enum of I8, complex as a
  compound of two floats. Anything else keeps the raw class description.

## Graph, Provenance metadata
Not applicable to the container. Attributes carry the metadata of the formats on top.

## Companion files and dependencies
External links (file name + path) and External Data Files messages point at other files; record them, do not follow.
Embedded formats: none. Codecs: zlib is in the stdlib; everything else is reported as unsupported.

## Inferences
- Addresses are relative to the base address, and the base address equals the signature offset. E3: `userblock.h5`
  walks fully with base 512.
- Chunk B-tree K = 32. E3 (node sizes tile the file).
- v2 B-tree internal-node arithmetic. E3 for depth 2 (link names, attribute names and chunks: every record is found
  and the totals match the headers; every node checksum verifies at the computed length).
- Fractal heap managed-ID field widths and the doubling table. E3 for the default heap parameters only (1200 and
  3000 link messages decode from the computed places; nested indirect block in `deep-*.h5`).
- Extensible array block sizes and element numbering. E3 for the default parameters only (every block checksum
  verifies at the computed length; chunk lists equal h5py's for 600 and 3000 chunks and the sparse far elements).

## Open questions / next session
1. Answered in TASK-18.1.3: the spec sections were re-read whole and the missing arithmetic taken from the library
   source (see Sources and Structures).
2. Still not produced as samples: layout 1/2, a fixed array with a page that is not written, layout flags bit 0 (h5py
   has no call for it), a filtered fractal heap, heap direct blocks with checksums, huge heap objects addressed from
   the ID, shared messages / committed datatypes, O or L other than 8, superblock 1, extensible array or heap
   parameters other than the library defaults. Tiny heap objects cannot occur for links or attributes.
3. No whole real file has been parsed (only 4 KiB heads). A Keras `.h5` and `.weights.h5` (TASK-41) are the first to try.
4. The v4 spec sizes the symbol-table name offset as L, the v3 spec as O. Both are 8 in every sample.
5. Free-space structures (`FSHD`, `FSSE`) and the superblock extension are left opaque.

## Test vectors
| Sample | Values |
| --- | --- |
| `earliest.h5` | root header 96; `/model_weights/dense/dense/kernel:0` header 8456, f4 little-endian, shape (3, 4), contiguous at 9056, 48 bytes; `/gz` 4 chunks of 1000, first at 19832, 835 stored bytes, filters shuffle, deflate(4), fletcher32; root attribute `keras_version` = `2.5.0` |
| `latest.h5` | root header 48; 16 dense links; `/chunked` fixed array of 6 chunks, first at 6224, 800 bytes |
| `new-latest.h5` | root header 48, 6 compact links; `/chunks/paged` header 8826, `FAHD` 9143, `FADB` 15511 (19 bytes), pages at 15530 (8196 bytes) and 23726 (3812); `/chunks/single_gz` header 1314, layout 5, one chunk at 6272 of 649 bytes; `/chunks/implicit` header 1582, 9 chunks of 24 bytes from 6921; located bytes 30,893 of 39,814 |
| `userblock.h5` | signature at 512; `/x` data at absolute 2560 (address 2048) |
| `dense-latest.h5` | `/many`: 1200 links; `FRHP` 785, root `FHIB` 86684 (277 bytes, 8 rows), name `BTHD` 931 (type 5, record 11, depth 2); `/attrs`: 44 attributes, huge-object tree type 1; `/idx/ea`: `EAHD` 34535, `EAIB` 34607 (298 bytes), data blocks of 150 and 278 bytes, 2 super blocks, 600 chunks; `/idx/bt2`: 225 chunks; located bytes 86,348 of 86,961 |
| `earray-latest.h5` (lab) | `/sparse`: `EASB` 59739 (598 bytes, page bits `81 00 ...`), paged `EADB` prefixes of 22 bytes at 69553 and 85967, pages of 8,196 bytes |

Priority note: Phase A: status=identified schema=none netron=yes samples=local(generated) blockers=none family=none(offset-linked object store) effort=L
