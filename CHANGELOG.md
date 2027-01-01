# Changes

What a user notices, by version, with the newest first. `./do release build` of yannt-ws takes the part of a version for its release notes.

## 0.1.0 (not released)

The first version.

- pparse-view adds an Explorer for folded namespace names and complete parse branches, an address bar in the native app, a terminal Explorer and an explore command.

- A command and a host in Rust and in Python, with one set of plugins: general formats, containers and codecs, and hunting for files inside others.
- Android bytecode (`dex`): classes, fields, methods and strings, and arrays in the code, in which a hunt looks for models. Hunting names VDEX, ODEX, compact DEX and OAT files.
- Android's binary XML and tables of resources (`axml`, `arsc`), with typed values. A package also says its name, version, label and permissions.
- Android packages and their relatives: `#ns+apk:/assets/model.tflite` is a file in one. pparse names who signed a package, but verifies nothing, and reads packages that mislead other tools as Android does.
- GIF, FLAC and TIFF: a hunt finds pictures and sounds in other files from their first to their last byte, although none of the three says how long it is. `parse` lists pictures, pages, frames and metadata, and unpacks nothing. Captures of tcpdump and Wireshark, Flash video, DPX, translations of gettext, BUFR and GRIB have frames now.
- cpio archives, in all five variants: `#ns+cpio:/etc/hostname` is a file in an initramfs, also where that is several archives one after another.
- Disks with a partition table, GPT or MBR: `disk.img#dev+gpt:/?id.index=2` is the second partition, and `dev+mbr` with 5 the first logical one. If the first table of GPT is damaged, the one at the end is read. A hunt goes into each part, and names it so.
- File systems: ext2, ext3 and ext4, FAT12, FAT16, FAT32 and exFAT. `usb.img#dev+mbr:/?id.index=1#ns+vfat:/DCIM/a.jpg` is a file on a stick. The names of deleted files are listed, too. On ext2 to ext4, their bytes are given as long as nobody else has their blocks, blocks that are only in the journal are read from there, and `xattrs` has the extended attributes.
- Discs with ISO 9660: names by Rock Ridge, Joliet or plain ones, files in several extents or packed with zisofs, and images to start from. `linux.iso#ns+iso9660:/[boot]/1-efi.img#ns+vfat:/EFI` goes into one. What only another view of the disc or an earlier session has is in the list `other_views`. An image that is a partitioned disk as well opens as a disc, and as a disk with `dev+gpt` or `dev+mbr`.
- UDF, the file system of DVDs and Blu-ray discs, up to revision 2.60, with virtual, sparable and metadata partitions: `disc.iso#ns+udf:/sources/install.wim`. A disc that has ISO 9660 as well opens as UDF, and `ns+iso9660` still reads the other one.
- SquashFS 4.0, the file system of routers, snaps and live systems, with all six compressions: `firmware.bin#ns+squashfs:/etc/passwd`. Only the blocks that somebody reads are unpacked. Of versions 1 to 3 there is only the superblock.
- EROFS, the file system of the system partitions of most new Android devices, of APEX files and of some container images: `system.img#ns+erofs:/build.prop`. All layouts and compressions that Linux 6.18 reads: LZ4, LZMA, deflate and zstd, shared parts, and packed inodes. Only the clusters that somebody reads are unpacked. The codec `lzma` has the format `micro` for it.
- F2FS, the file system for user data of Android devices: `userdata.simg#dev+android-sparse:/#ns+f2fs:/media/0/model.tflite`. With compressed files (LZO, LZ4, zstd), either checkpoint, the copy of the superblock, and what was written after the last checkpoint. Encrypted files are listed and marked.
- Boot images of Android: `boot.img`, `init_boot.img` and `recovery.img` of all versions, `vendor_boot.img`, and `dtbo.img`. The ramdisks and device trees in them are read, too: `boot.img#ns+android-boot:/ramdisk`.
- Updates of Android, whose `payload.bin` has all partitions: `ota.zip#ns+zip:/payload.bin#dev+android-ota:/?id.name=system#ns+erofs:/build.prop`. Only what somebody reads is unpacked. An incremental update lists its operations, and says what it needs from the version before.
- Limits for damaged disks: parsers begin at most 16 deep in one another, and a hunt says which part it searched only up to its limit (`searched only in part`, and `stopped` in JSON).
- Android's verified boot: `vbmeta.img`, and with `system.img#ns+avb:/` the tree of hashes and the footer behind a file system. Nothing is verified.
- Images of CDs with whole sectors: `game.bin#dev+rawcd:/?id.index=1#ns+iso9660:/README.TXT`. Tracks are found without a cue sheet, and with one, `game.cue#ns+cue:/02` is a track. `--parser rawcd-checked` compares the checksums of all sectors.
- Disks of QEMU, QCOW2 and the older QCOW, with all kinds of clusters: `vm.qcow2#dev+qcow2:/#dev+gpt:/?id.index=1` is a partition on one, and `?id.name=before` or `?id.index=1` in the first part chooses a snapshot. The name of an image under it is shown, but that file is never opened by itself.
- Disks of VMware (VMDK), all kinds that `qemu-img` writes, and those in OVA files: `vm.ova#ns+tar:/vm-disk1.vmdk#dev+vmdk:/#dev+gpt:/?id.index=1`. If the disk is in several files, `--volumes` gives them.
- Device trees and the FIT images of U-Boot: `board.dtb#ns+fdt:/soc/ranges` is a property, and `image.itb#ns+fit:/images/kernel-1` an image, also if its data is behind the tree. CRC-32 and SHA-256 are compared, and signatures are listed.
- U-Boot: legacy images (`fw.uimage#ns+uimage:/0`), and environments (`env.bin#ns+uboot-env:/bootcmd`), of which a hunt finds both copies by their checksums and says what was changed. If `mtdparts` or a device tree on a flash chip says how it is divided, a hunt goes into its partitions: `flash.bin#dev+mtd:/?id.name=kernel`. The tables of the ESP32, of Qualcomm and of RedBoot are read as well.
- Sparse images of Android, as fastboot gets them: `system.img#dev+android-sparse:/#ns+ext4:/build.prop`. `--volumes` gives the other parts of a split one.
- The super partition of Android with its logical partitions: `super.img#dev+android-super:/?id.name=system_a`, for both slots, also inside a sparse image. `--volumes` gives other devices that it lies on.
- UBI, the layer between a flash chip and its file systems: `dump.bin#dev+ubi:/?id.name=rootfs` is a volume, put together from blocks that lie anywhere on the chip.
- UBIFS, the file system in most volumes of UBI: `dump.bin#dev+ubi:/?id.name=rootfs#ns+ubifs:/etc/passwd`, or an image by itself. What was written last is taken from the journal, and if the index is damaged, the files are collected from all nodes.
- JFFS2, the file system of older small devices: `dump.bin#ns+jffs2:/etc/passwd`, in both byte orders, and with all of its compressions, also the LZMA of OpenWrt. The codec `rtime` has the two that nobody else uses.
- YAFFS2 and YAFFS, the file systems of older Android devices: `dump.bin#ns+yaffs2:/build.prop`, for pages of 512 bytes to 16 KiB, in both byte orders. Deleted and replaced files are listed, too. From a dump without spare bytes, there are only the names and sizes.
- Dumps of NAND chips with the spare bytes of each page: `dump.bin#dev+nand:/?id.index=0#dev+ubi:/?id.name=rootfs` is a volume of UBI in one. If the size of a page isn't found, `--parser nand-2048-64` says it.
- LogFS is recognized by its superblock, and its files aren't read: nobody knows an image of it.
- A hunt no longer runs without an end if a container has an entry that is all of it.
- LVM: `disk.img#dev+lvm:/?id.name=laptop/root#ns+ext4:/etc/hostname` is a file on a logical volume: linear, striped, a mirror, RAID 0 to 10, thin, or a snapshot. A half of a mirror that is missing or out of date is left out. If a part of one is on another disk, its bytes are an error that names the disk, and what is here can be read. `--volumes b.img` gives the other disk, for an image over another one, too, and a hunt in a folder says which disks belong together. If all of them are there, it opens them together and looks into the volumes that lie on several.
- A JSON file or a pickle of which a part can't be read ends there with an error at once, and not after 100,000 attempts.
- The wheel has the plugins in it. Packages of others can bring more, with entry points.
- pparse finds plugins that lie beside it without being told.
- pparse-view shows a file in a terminal, in VS Code, or in a window of its own. It was numbered by itself before, up to 0.6.2, and has the version of pparse from now on.
