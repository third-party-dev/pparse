# Disks: partitions, volumes, file systems and disk images

What the parsers of these formats have in common: how their parts are called in a path, what the value of a file says, where its bytes are, and what is said about the rest of a disk. The
rules are for parsers. The host needs one thing for them, parts with `dev+` ([unipath.md](unipath.md)); everything else is what archives use today.

**Status: decided (2026-12-29)**, before the first of these parsers was built. "What was decided" at the end has the alternatives that were not taken.

Words: a **table** divides a disk (MBR, GPT, LVM, UBI, Android's super partition), an **image** wraps one (QCOW2, VMDK), and a **file system** holds files. What is in a table is a **part**.

## 1. Names in a path

A chain goes from the file to the disk, to the part, to the file system, to the file:

```
disk.qcow2#dev+qcow2:/#dev+gpt:/?id.index=2#ns+ext4:/etc/hostname
```

| Part of a path | Gives | Bytes |
|---|---|---|
| `dev+TABLE:/?id.KEY=VALUE` | one part of the table | those of the part |
| `dev+TABLE:/` | the table itself | the whole disk |
| `dev+IMAGE:/` | the image itself | the disk in it, as a computer would see it |
| `dev+IMAGE:/?id.KEY=VALUE` | one of several disks in it, such as a snapshot | those of that disk |
| `ns+FILESYSTEM:/NAME` | a file, by its path in the file system without the first `/` | the file's |
| `ns+FILESYSTEM:/` | the file system itself | all of it |

Tables and images are `dev+` and file systems are `ns+`, as in unipath's registry, whose names and keys are used where there are any:

| Format | Driver | Keys |
|---|---|---|
| GPT | `dev+gpt` | `id.guid` (of the part, not of its type), `id.index` |
| MBR | `dev+mbr` | `id.index` |
| LVM | `dev+lvm` | `id.uuid`, `id.name` (`group/volume`), `id.index` (the place in the metadata, which changes) |
| LUKS, md | `dev+luks`, `dev+md` | `id.uuid`; no parser is planned |
| ext2, ext3, ext4 | `ns+ext4` | |
| FAT | `ns+vfat` | |
| exFAT, ISO 9660, UDF, SquashFS, EROFS, F2FS | `ns+exfat`, `ns+iso9660`, `ns+udf`, `ns+squashfs`, `ns+erofs`, `ns+f2fs` | |

These are new. unipath's registry gets each of them together with its parser:

| Format | Driver | Keys |
|---|---|---|
| QCOW2, VMDK | `dev+qcow2`, `dev+vmdk` | `id.index`, `id.name` for a snapshot |
| Android sparse image, super partition | `dev+android-sparse`, `dev+android-super` | the latter: `id.name` |
| raw CD image | `dev+rawcd` | `id.index` for a track |
| cue sheet | `ns+cue` | the name is the number of a track as it is written there, `01` |
| UBI | `dev+ubi` | `id.index`, `id.name` for a volume |
| UBIFS, JFFS2, YAFFS2, LogFS | `ns+ubifs`, `ns+jffs2`, `ns+yaffs2`, `ns+logfs` | |
| cpio | `ns+cpio` | `id.occurrence`, as for tar |
| U-Boot legacy image, FIT | `ns+uimage`, `ns+fit` | |
| device tree | `ns+fdt`; `ns+fit` is the same parser | |
| U-Boot environment | `ns+uboot-env` | |
| Android update (`payload.bin`) | `dev+android-ota` | |
| Android boot images, `dtbo.img` | `ns+android-boot`, `ns+android-dtbo` | |
| Android verified boot | `ns+avb` | |
| flash chip | `dev+mtd` | `id.index`, `id.name` |
| dump of a NAND chip with the spare bytes of its pages | `dev+nand` | `id.index` is always 0 |

- **A disk can have itself in it:** a damaged or hostile entry can say that its bytes are the whole disk. Such a part or file keeps its range, but no parser looks into it, and a file gets the error `malformed`. An entry that is any shorter than its disk comes to an end by itself.
- An index is decimal and is the one that Linux shows: 2 is `/dev/sda2`. Parts of an MBR's extended partition begin at 5.
- A UUID or GUID is written in small letters with hyphens, as `blkid` prints it. GPT's fields are in mixed byte order, and the text follows that.
- **ext2, ext3 and ext4 are one parser.** It is called `ext4`, as the driver in Linux that mounts all three, and that is what pparse writes. `ns+ext2` and `ns+ext3` open the same. The root's `variant` says which of them it is, so
  `ns+ext4:/?is.variant=ext2` checks it.

- **SquashFS** has its tables packed. They are read through one mapped source called `tables`, in which the block whose head is at byte n of the disk begins at n * 8192. The root is `{version, compression, block_size, inodes, fragments, size, crtime}`, and `{version, byte_order, size}` for versions 1 to 3, which are `unsupported`.
- **EROFS** (`erofs`) has the root `{uuid, label, block_size, inodes, size, crtime, compression, features, unknown_features, devices}`: `compression` is the list of those that the superblock allows, and `features` that of what a reader has to know. With a bit that nobody knows, `unknown_features` is there in hexadecimal, and the root has the error `unsupported` and no files. `devices` is a list of `{name, size}`; bytes on another device are `missing` unless they are in the same file, behind the blocks of the first one.
  A file that is packed, in chunks, or a hole has a child `data` over a mapped source `{map: LENGTH, name: "unpacked", note: [numbers]}`. The numbers are for the parser alone, and the inputs are the first 16 bytes of the inode, the disk, and up to two sources that the parser made before: the file for parts of others, and the one for packed inodes. So the index of a file is only read with its bytes.
- **F2FS** (`f2fs`) has the root `{label, uuid, block_size, size, features, devices, state, journal, free_areas, free}`. `features` has the words of `mkfs.f2fs`, and `devices` is a list of `{name, size}`, if there are several: `size` of the root is that of the first. `state` is `clean`, or `dirty` if the last checkpoint isn't that of an unmount.
  `journal: "replayed"` is there if nodes were found that a program had written with `fsync` after that checkpoint: files are as they say, as after the next mount. A file with `encrypted: true` has no bytes, and its name is what is on the disk.
  A compressed file, and one in more than 4096 pieces, is a mapped source, as in EROFS. Its inputs are the first 16 bytes of the inode, the disk, and for a cluster whose blocks don't follow each other a third: another mapped source, `raw` blocks in the order of the file.

## 2. The value of a file

The fields are those of tar, with the same names and the same words. A field that the format doesn't have is left out, never 0.

| Field | Meaning |
|---|---|
| `name` | the full path without a first `/`, and without a last one for a directory |
| `size` | the length of its bytes |
| `valid_size` | exFAT: how many of them were ever written, if not all were. The rest reads as zeros |
| `mode` | the permissions, without the bits for the type |
| `uid`, `gid` | numbers |
| `mtime`, `atime`, `ctime`, `crtime` | written, read, changed, created: seconds since 1970 in UTC, negative before that. `mtime_ns` and so on have the rest in nanoseconds, if it isn't 0 |
| `typeflag` | `regular`, `directory`, `symlink`, `hardlink`, `chardev`, `blockdev`, `fifo`, `socket`, `whiteout`, `other` |
| `inode` | the number of the inode, or for FAT and exFAT the first cluster |
| `linkname` | where a symbolic link leads, as it is stored |
| `rdev` | `[major, minor]` of a device |
| `encrypted` | `true` if the bytes, or the names in a directory, need a key. The file has no bytes then, and the names are those on the disk |
| `xattrs` | extended attributes, a map of name to bytes. One of more than 4,096 bytes gives its length |

- **A name keeps its bytes.** UTF-8 is text. Other bytes are encoded text, as an archive's names are. Names in UTF-16 become text, with U+FFFD for half of a surrogate pair. If two files have the same path, `id.occurrence` chooses.
- **A name that would lead elsewhere stays as it is:** a `/` or a zero in one name, `.`, `..` or an empty name is damage, and an error (`malformed`) on the entry, which is still given.
- **A time without a time zone is no number.** FAT stores the local time of a computer that nobody knows, so it is text, `2024-05-01 12:30:08`, without a zone. exFAT and ISO 9660 can say the zone, and then it is a number.

The file `etc/hostname` in an ext4 file system:

```
{name: "etc/hostname", size: 7, mode: 420, uid: 0, gid: 0, mtime: 1714566608, atime: 1714566608, ctime: 1714566608,
 crtime: 1714566608, mtime_ns: 120000000, typeflag: "regular", inode: 1311}
```

A part of a table, whose size is that of its span:

```
{index: 2, guid: "5e2a9a6c-1f08-4b7d-8c41-0d52aa77f19b", type: "0fc63daf-8483-4772-8e79-3d69d8477de4", type_name: "linux", label: "root"}
```

**The children of a table's root are in the order of their numbers:** the first child is the table itself (`area`, "table"), and child number N is part N. A place in the table without a part is a node of the kind `area` with `{area: "unused", index: N}`.
The other areas come behind the parts, and are left out if the disk is cut: nobody knows then what else is on it. So a place in the tree gives the path, and a hunt writes `dev+mbr:/?id.index=5` for the content `at` 5.

A part that only holds other parts, as the extended partition of an MBR does, has no span, and its place is in `offset` and `size` (bytes). Otherwise everything in it would be there twice.

**A CD has no table**, so the first child of `rawcd` is an area `table` without a range. A track of data has a child `data` with the bytes of its sectors, 2,048 of each, and its place on the image is in `offset` and `size`; a track of music has its range. Both say in `first` and `sectors` where they
are in sectors. A track in a cue sheet is a reference to a file beside it, with `offset` and `length` ([unipath.md](unipath.md), "References to other files").

**An image of a disk** (`qcow2`, `vmdk`) has the disk twice, over one mapped source: in the first child, an `entry` `{index: 0, size}` that a hunt goes into, and in the last one, a `data` of the root, which is what `dev+qcow2:/` stands for. Between them is an `entry` `{index, id, name, size, crtime, crtime_ns, state_size}` for each snapshot, each with a
child `data`. The root is `{variant, version, size, cluster_size, backing_file, backing_format, data_file, encryption, compression, state, features, snapshots}`, where `variant` is `qcow2` or `qcow`, and `state` is `clean` or `dirty`.

`vmdk` is the same, without snapshots. Its root is `{variant, type, version, size, grain_size, compression, cid, parent_cid, backing_file, state, part, extents}`: `variant` is `sparse`, or `descriptor` for a text that only names other files, `type` is VMware's word for the kind, and `part: true` is one of several files of a disk, which doesn't say which others belong to it. If the disk is in other files, an area
`{area: "extent", index, type, access, size, file, offset, length}` follows the entry for each piece, where `offset` and `length` are there only if the bytes lie in that file as they are.

A sparse image of Android (`android_sparse`) is the same, too, with the root `{version, size, block_size, chunks, unset, checksum}`. Of some blocks it says that nobody cares what is in them. They are read as zeros, as in a file that `simg2img` makes, and `unset` says how many bytes that are, since on a device they are what was there before. If the image was split for fastboot, the other parts are given as `volumes`, in any order: a block is taken from the last one that says something about it. `checksum` isn't compared.

The other files that an image needs are never opened because of their names, not even those beside it. A parser that `takes` `volumes` gets them from the caller. Without them, the bytes that they have are `missing` with the error `truncated` and the name of the file, and are never zeros.

**An image of UBI** (`ubi`) has the root `{version, image, block_size, data_size, blocks, free, old, damaged, erased}`: `image` is the number that all blocks of one image have, `data_size` what a block has without its headers, `old` how many blocks were replaced by newer ones, and `erased` the least and the most often that a block was erased. **Child number N is volume N, from 0 on**, as in
`/dev/ubi0_0`: an `entry` `{index, name, type, size, blocks, written, grows}` with a child `data` over a mapped source, or an area `unused`. A block that isn't there is `ff` in all bytes in a volume of the type `dynamic`, as Linux reads it, since nobody can tell whether it was ever written. In one of the type `static` it is missing.

**A file system of UBIFS** (`ubifs`) has the root `{version, uuid, compression, block_size, erase_size, size, features, state, journal}`: `state` is `dirty` if it was in use, and `journal` is `replayed` if files were written after the last commit. They are read as Linux would after a power failure, and nothing is written. Without a usable index there is no `journal`, and an error of the root says that the files were collected from all nodes. A file that is encrypted has `encrypted: true` and no bytes, and its name is the encrypted one.

**A file system of JFFS2** (`jffs2`) has the root `{byte_order, erase_size, records, damaged}`: `erase_size` is there if something says so, `records` is the number of nodes, and `damaged` counts the places with nodes that have a wrong checksum. With one, the root has an error, since something older can show then. The files of a directory are in the order of the bytes of their names.

**A file system of YAFFS2 or YAFFS** (`yaffs2`) has the root `{variant, byte_order, page_size, spare_size, tags, pages, damaged}`: `variant` is `yaffs2` or `yaffs1`, `tags` the place in the spare bytes where a page says to whom it belongs, `pages` how many belong to a file, and `damaged` how many have tags that can't be. In the list `deleted` are files that were deleted or replaced, with their bytes if none of their pages is missing. If the dump has no spare bytes, `spare_size` is 0, the root has the error `unsupported`, and there is an entry without bytes for each header, also for older ones: its name is without a path, and `parent` is the number (`inode`) of its directory.

**A dump of a NAND chip with spare bytes** (`nand`) has the root `{page_size, spare_size, pages}`. Its only entry `{index: 0, size}` has a child `data` with the pages without the spare bytes, over a mapped source, into which other parsers go. No checksum is used to correct anything, since each controller has its own. If the sizes can't be found, the caller chooses a profile that says them: `nand-2048-64`.

**Of LogFS** (`logfs`) there is only the superblock: `{block_size, segment_size, size}`, with the error `unsupported`.

**The super partition of Android** (`android_super`) has the root `{variant, version, block_size, metadata_size, slots, size, virtual_ab, devices, groups}`: `variant` is `super`, or `empty` for the image without contents that `fastboot wipe-super` gets, `slots` the numbers of the slots whose table could be read, `devices` a list of `{name, size, missing}`, and `groups` one of `{name, maximum_size}`, where 0 is no limit. The first child is the area `table`. Then comes an `entry` `{index, name, size, group, slots, attributes}` for each partition: `slots` are those whose table has it like this, so that a partition that is the same for both slots is there once. If two differ, the one of the first slot comes first. `attributes` are `readonly`, `updated` and `disabled`. A partition in a single piece has its range, and any other a child `data` over a mapped source. Behind them are the areas `gap`. If the partitions lie on several devices, the others are given as `volumes`: which one is which is known from its size, and otherwise from the order. The snapshots of an update (`-cow`) have the error `unsupported`, and nothing is made of them.

**An update of Android** (`android_ota`) has the root `{variant, version, minor_version, block_size, max_timestamp, partial, groups}`: `variant` is `full` or `incremental`, `partial: true` says that the device has more partitions than these, and `groups` is a list of `{name, maximum_size, partitions}`. The first child is the area `table`, the header with the manifest.
Then comes an `entry` `{index, name, size, operations, sha256, old_size, old_sha256, version}` for each partition. `operations` is a list of `{type, count, packed_size, size}`, one for each kind of operation, with the names of the manifest in small letters. A partition that a single operation puts there as it is has its range, and any other a child `data` over a mapped source. What the update discards is read as zeros. If one operation needs the partition from the version before, the entry has no bytes, and the error `truncated`. Behind the partitions are the areas `signature`.
Neither the hashes nor the signatures are compared: `sha256` is what `pparse get ... --bytes | sha256sum` has to give.

**A physical volume of LVM** (`lvm`) has the root `{uuid, size, group, group_uuid, seqno, extent_size, volumes, missing, history}`: `volumes` has the UUIDs of all physical volumes of the group, `missing` those that aren't here, and `history` a list of `{seqno, time, description, offset}` for older versions of the metadata. The first child is the
label and the header of the metadata (`area`, "table"). Then comes an `entry` `{index, name, uuid, size, type, complete, visible, pool, origin, stale, crtime, tags}` for each logical volume of the group. One in a single piece on this disk has its range, and any other a child `data` over a mapped source. A pool has no bytes, only its volumes do. `type` is LVM's word, or `linear` for one stripe,
or `mixed`. `pool` is the thin pool that a volume is in, and `origin` what a snapshot or a thin volume was made of. `stale: true` says that the volume has a cache that can have newer blocks: its bytes are those behind the cache. `complete: false` says that a part of it is on a volume that isn't here; the entry's error has the UUID. A mirror is complete if one half of it is here and up to date. What has to be worked out from the parity of RAID 4, 5 or 6 isn't, and counts as missing. `visible: false` is a part of another volume, and has no bytes. Behind the entries are the areas `metadata` and `gap`. The other volumes are given as `volumes`, in any order. A copy of a volume, or one of another group, is an error
of the root and isn't used.

The label is in `label` and not in `name`: it is no path, several parts can have the same, and a hunt would take `x.zip` for the name of a file.

**A device tree** (`fdt`) is flat, too. The root is `{version, size, boot_cpu, reserved, variant}`: `reserved` has `[address, length]` for each reserved memory, and `variant` is `fit` if there are images in it, else `dtb`. In the order of the tree follow a `node` `{name}` for each node and a `property` `{name}` for each property, with full paths without the first `/`.
A property has its value as its range. The format doesn't store types, so the value is also in one of three fields, by the same guess as that of `dtc`: `text` (a list if there are several), `cells` (numbers of 32 bits), or `bytes`. None of them is there for an empty value, or one of more than 4 KiB.

An image of a FIT is no `node` but an `entry` `{name: "images/kernel-1", description, type, arch, os, compression, load, entry, size, hashes, unchecked, signatures}` behind its properties and nodes. Its range is the data, wherever that is, and what is in it is identified. `hashes` is a map of the algorithms. CRC-32 and SHA-256 are compared, and a wrong one is an error;
the others are named in `unchecked`. `signatures` has the algorithms, and nothing is verified.

**A legacy image of U-Boot** (`uimage`) has the root `{name, type, arch, os, compression, load, entry, crtime, size}` and an `entry` `{name, size}` for each part, whose name is its number from 0 on, as in `dumpimage -p`. In front of them are the areas `header`, and for several parts `table`. An area `data` follows them, if all of it is there: the checksum is that of all data, so a wrong one is an error of that area,
or of the entry if there is only one.

**An environment** (`uboot_env`) has the root `{variant, size, copies, current}`, an area `copy` `{index, crc32, flag}` for each copy, and then a `property` `{name, text}` for each variable of the current copy. What is different in the other copy follows with `[old]/` in front of its name.

**What starts Android** (`android_boot`) has the root `{variant, version, page_size, board, cmdline, os_version, os_patch_level, kernel_addr, ramdisk_addr, second_addr, tags_addr, dtb_addr, id}` with the `variant` `boot` (also for `recovery.img` and `init_boot.img`) or `vendor_boot`, as far as the version of the header has them. Each part is an `entry` `{name, size}` with the names that `unpack_bootimg` gives its files: `kernel`, `ramdisk`, `second`, `recovery_dtbo`, `dtb`, `boot_signature`, `vendor_ramdisk`, `vendor_ramdisk00` and so on, `bootconfig`.
If there is a table of ramdisks, each of them also has `type`, `label` (its name there) and `board_id`, and there is no `vendor_ramdisk` for all of them. `wrapper: "mediatek"` says that 512 bytes of a header are in front of the part. A header of a version that isn't known has the error `unsupported`, and no `version`; in some old images, the size of the device trees is in its place, and they are the entry `dt`. Behind the parts are the areas `header` and `table`. If the partition has a footer of verified boot, an entry `vbmeta` and an area `footer` follow.
The third `variant` is `dtbo`, a table of device trees. Its entries `{name, size, id, rev, compression, custom}` have their number from 0 on as the name. In `board_id` and `custom` are numbers whose meaning only the vendor knows, without the zeros at the end.

**Android's verified boot** (`avb`) has three variants:

- `vbmeta`, a description: `{variant, version, algorithm, rollback_index, rollback_index_location, release, flags, key_bits, key_sha1}`. The areas `header`, `signature`, `key` and `key_metadata` come first. Then follows a `property` `{name, text}` or `{name, bytes}` for each property, and a `node` `{name, type, ...}` for each other descriptor, named after its partition: `hash` and `hashtree` with `size`, `algorithm`, `salt` and `digest`, `chain` with `key_sha1`, and `cmdline` with `text`.
- `partition`, one with a footer: `{variant, version, size, vbmeta_offset, vbmeta_size}`, with the entries `image` and `vbmeta` and the areas `hash_tree`, `fec` (what repairs it) and `footer`. A file system is in front, so such a file is identified as that, and this view has to be asked for: `system.img#ns+avb:/`.
- `footer`, one that a hunt has found by itself, since it doesn't say where its partition begins.

Nothing is verified, neither hashes nor signatures.

**A flash chip** (`mtd`) has the root `{source, device, size, parts, loaders}`. `source` is what described the partitions: `esp32`, `qualcomm` or `redboot` for a table, `mtdparts` or `fixed-partitions` for a text. Child number N is partition N, from 0 on as in Linux, an `entry` `{index, name, read_only, encrypted, type}`. Behind them are the areas `gap`, and a `table` `{source, device, fits, used, parts}` for each description on the chip, also for those that don't
fit. Its `parts` are lists of name, offset and size, or `rest` in place of the size.

## 3. Directories

**The tree is flat:** each file and each directory is a node of the kind `entry` below the root, with its full path, as in tar and zip. The order is that of the directories as they are stored, each one before what is in it.

```
entry  {name: "etc", typeflag: "directory", ...}
entry  {name: "etc/hostname", typeflag: "regular", ...}
```

So the paths, a hunt and everything that reads archives work with file systems at once. It has a price: one path reads all directories first. Measured with a tar of 300,000 empty files (2026-12-29): 4.3 s and 160 MB in the Rust host, that is 14 µs and
500 bytes for each file; 94 s and 320 MB in the Python host.

- A parser reads one directory after another, in steps, and keeps only what is to be read. It never reads the bytes of files.
- **A directory is read once.** One that is met again, by its inode or first cluster, is a loop or a second name: it is an entry with the error `malformed`, and isn't entered. Paths are at most 4,096 bytes and 256 levels.
- A damaged directory is an error on its entry, and the walk goes on with the next one.

## 4. The bytes of a file

| Stored as | Given as |
|---|---|
| one extent | the entry's span |
| several extents | a child `data` over a source made by `join` |
| with holes, or a tail that was never written | a child `data` over a mapped source ([step-contract.md](step-contract.md), "Maps") that the parser itself makes: `{map: LENGTH, name: "sparse", pieces: [place, length, ...]}`, with -1 as the place of zeros. So a hunt steps over a hole and doesn't read it |
| in blocks that are packed one by one | the same, with the name of the packing, such as `zisofs`. The place of a packed block is `[codec, offset, length on the disk, bytes to leave out]`, where `codec` is the number of one that the parser knows |
| in rows with something between them, such as the sectors of a CD | the same. The place of rows is `[offset, from one to the next, bytes in each]` |
| in the inode or the directory (inline) | a span there |
| compressed | a child `data` over the codec's source, for several blocks joined |
| nothing (directories, devices, links) | no span |

- A file in several pieces has the child `data` also when the disk ends and only one piece is left. The error that the disk ends is there, and not on the entry.
- Extents that lie next to one another are one. The last one ends at `size`, not at the end of its block.
- An extent outside of the file system, or a map that never ends, is an error on the entry. What comes before it is given.
- **A hard link is a second name and not a second copy.** The first entry of an inode has the bytes, or in a cpio archive the one that comes with them. The others have the same value, but `typeflag: "hardlink"`, no bytes, `linkname` with the name of that entry, and `link: "hard"` with the same name as `target`. A path to it goes on to the first, by the rule for links in unipath.md,
  and a hunt looks at the bytes once.
- **A symbolic link isn't followed**, as in tar: it says where it leads in `linkname`.

A file of 10,000 bytes in blocks of 4,096, whose second block is a hole:

```
entry  {name: "var/log/x", size: 10000, ...}
  data   {map: 10000, name: "sparse", pieces: [8192, 4096, -1, 4096, 20480, 1808]}
```

## 5. Several views of the same files

ISO 9660 can name its files three times: in plain capitals, by Rock Ridge, and by Joliet. **There is one tree, with the names of one view:** Rock Ridge if the disc has it, else Joliet, else the plain names. That is what Linux shows. The root says it:

```
{variant: "rock-ridge", views: ["plain", "rock-ridge", "joliet"], ...}
```

- The profiles `iso9660-joliet` and `iso9660-plain` open the same disc by another view: `disc.iso#ns+iso9660-joliet:/docs/Read me.txt`. Nothing is identified as them. If the disc doesn't have the view, that is an error (`unsupported`).
- **What the chosen view doesn't have isn't lost:** files whose bytes only another view names are in a list `other_views` beside the entries, each with its `view`. A disc that shows different files to different systems is worth knowing about.
- **An earlier session is a view, too:** the tree is that of the newest one, and files that were removed or replaced since are in `other_views` with `view: "session-1"`. The root counts them in `sessions`.
- **An image to start from** (El Torito) that no file of the tree has is an entry `[boot]/N-PLATFORM.img`, with N from 1 on and `x86`, `powerpc`, `mac`, `efi` or `other`. One that is a file is an area `boot` with its path in `file`. Both have `index`, `platform`, `emulation` and `bootable`.
- A short name (8.3) beside a long one is `short_name` in the same entry.
- UDF and ISO 9660 on one disc are two file systems with the same bytes: `udf` names `iso9660` in `supersedes`, and `ns+iso9660:` opens the other one. In a hunt, only `udf` is found then. Its root names what else is there in `hybrid`.
- **A named stream** beside the bytes of a file, as UDF has them, is an entry `[streams]/PATH/NAME`. They come behind all files.

## 6. What is not a file

A node of the kind `area` below the root says what a range is for: `{area: WORD}`, with the range as its span, and what else is known of it.

| Word | What it is |
|---|---|
| `boot` | boot code: of an MBR, a boot sector, El Torito |
| `table` | the table itself, and its copy; the superblocks, bitmaps, inodes and file tables of a file system |
| `journal` | the journal or the log |
| `header`, `footer`, `signature`, `key`, `key_metadata`, `hash_tree`, `fec` | in images that a boot loader reads: section 2 |
| `unused` | in a table: a place without a part, which has no range |
| `gap` | on a disk: between the parts, before the first and behind the last |
| `slack` | in a part: behind the end of its file system |
| `free` | in a file system: what no file uses |

An MBR disk with one part, whose boot loader has more code in front of it:

```
area   {area: "table"}    446+66
entry  {index: 1, type: 131, type_name: "linux"}   1048576+...
area   {area: "unused", index: 2}
...
area   {area: "boot"}     0+446
area   {area: "gap"}      512+1048064
```

- **A hunt searches all of it without being told.** What no entry covers is a gap in the sense of [hunting.md](hunting.md), "Inside of findings". Areas are for people and for viewers, and nothing depends on them.
- So they may be incomplete: at most 1,024 of the kind `free`, the first ones. The root counts them all, in `free_areas` and `free` (bytes). What is left behind the end of a file in its last block isn't listed, since that would be one area for each file.
- **Deleted files** are in a list `deleted` beside the entries, a node of the kind `array` as in an archive with several lists. Their values are those of entries, as far as they are left. A path finds one only if no file has its name. Where a file system still knows the blocks of such a file, and nobody uses them now, it has its bytes. `dtime` is when it was deleted, and `orphan` is `true` if it was open then and never closed. One whose name is gone is called by its inode, `<14>`.
- A `rest` behind the format is a node of the kind `trailing`, as everywhere.

The root's value has what the superblock says, with these names where they apply: `variant`, `label`, `uuid`, `block_size`, `blocks`, `size` (bytes), and `state`, `clean` or `dirty`. `journal` is `clean`, `replayed` if its newer blocks were read in place of those on the disk, `damaged` if only some of them could be, or `external` if it is on another disk. The bytes of a file can lie in the journal then. A FAT serial number is written as `blkid` does, `1A2B-3C4D`. Where a file system has a list of features, it is in `features`, with the names that its own tools use. One that nobody can do without and that isn't read here is in `unsupported`, too: then the root is given, with an error, and no files.

## 7. Identification far from the start

These formats have their mark behind a boot sector, or behind 32 KiB that belong to nobody:

| Format | Mark | At |
|---|---|---|
| MBR, FAT, exFAT | `55 aa`; exFAT has `EXFAT   ` at 3 | 510 |
| GPT | `EFI PART` | 512, or 4096 |
| LVM | `LABELONE` | 0, 512, 1024 or 1536 |
| ext | `53 ef` | 1080 |
| F2FS, EROFS | `10 20 f5 f2`, `e2 e1 f5 e0` | 1024 |
| ISO 9660 | `CD001` | 32769 |
| UDF | `NSR02` or `NSR03` | 34817, or 2048 more for each descriptor before it |

- **A signature in `magic` ends at 65,536 at the latest.** Both hosts read that much of a file or of an entry, and no more: a mark behind it never matches. All of the above are inside.
- A probe can read anywhere in the source ([identification.md](identification.md), "The probe step"), so it checks what is further on, such as the anchor of UDF at 524,288.
- **A mark of two bytes needs a probe:** the entry has the rank `structure`, and the probe says `false` when the numbers beside the mark make no sense.
- **The boot sectors look alike.** `55 aa` at 510 is there in an MBR, in FAT, exFAT and NTFS, and on discs that also start from a USB stick. So the probes exclude each other: `vfat` and `exfat` need their own numbers. `mbr` needs a partition table in which each entry is empty or starts with `00` or `80`, with
  at least one that isn't empty, and says `false` for a boot sector of a file system. `gpt` names `mbr` in `supersedes`, since a GPT disk has an MBR for old programs, and `iso9660` names both. The root of such a disc has `hybrid`, a list with `mbr`, `gpt` or both, and `dev+gpt:` or `dev+mbr:` opens the other view. In a hunt, the judges of the two tables say `no` if a disc's descriptor is at 32,768 of the same disk.

Inside of a table, each part is identified by its bytes and without a name (`identify` with an empty one), so a label doesn't count.

## What was decided

| | Decided | Not taken |
|---|---|---|
| The tree (3) | flat, with full paths, as in archives. Nothing new in the hosts, and a path into a file system of a million files takes about 15 s in Rust, and 5 minutes in Python | each directory is a node that is loaded when somebody looks into it. A path is found at once, and a viewer opens a large disk at once. Both hosts have to learn to walk such a tree, in paths and in hunts: in Python `unipath.py` and `contents.py` |
| Views (5) | one tree, and a profile for each other view | a tree for each view. Every file is there two or three times, and a hunt has to know that they are the same |
| New names (1) | those in the second table | others |
| What a hunt prints for a part | `dev+gpt:/?id.index=2`. The reports of both hosts write it (`hunt_report.py`, `report.rs`) | the path as it was, `ns+pparse:/3?id.parser=gpt&id.pversion=0.1.0`. It works, but nobody can read it |
