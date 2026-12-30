# Android images

A phone is a Linux computer whose disk nobody was meant to take apart. Google and the makers of phones publish what is on it all the same: as **factory images**, to set up a phone from nothing, and as **updates**. Many models are in there, for the camera, the keyboard and the voice assistant. This chapter shows how to get to them.

> **The question.** You unpack a factory image and find `super.img`, `boot.img` and `vbmeta.img`. Which one has the files, and what are the others for?

An app is another matter. It comes as an APK, which is a ZIP, and has its place in the chapter "More models in archives".

All images here are toys of a few KB, made by scripts. No image of a real phone was used for this chapter.

## Which file has what

| File | What it is | In a path | Models? |
| --- | --- | --- | --- |
| `super.img` | the disk with `system`, `vendor`, `product` and more | `dev+android-super` | most of them |
| `system.img`, `vendor.img` | one of these by itself | `ns+erofs` or `ns+ext4` | yes |
| `userdata.img` | what belongs to the user; empty in a factory image | `ns+f2fs` or `ns+ext4` | those that apps have loaded |
| `boot.img`, `init_boot.img`, `vendor_boot.img` | the kernel, and the first small file system | `ns+android-boot` | hardly ever |
| `dtbo.img` | changes to the list of the hardware | `ns+android-dtbo` | no |
| `vbmeta.img` | hashes of all the others, signed | `ns+avb` | no |
| `payload.bin` | all of them, packed, in an update | `dev+android-ota` | as in `super.img` |

If you only want to know if there's a model, run `pparse hunt` on each. It goes through every layer that follows here. The rest of the chapter is for those who want to know what they see.

## Sparse: a disk without its empty parts

The program that writes images to a phone is called **fastboot**, and it sends them over a USB cable. A disk that is mostly empty would take long. So these images are **sparse**: the empty parts are only counted.

```console
$ xxd -l 40 super.simg
00000000: 3aff 26ed 0100 0000 1c00 0c00 0010 0000  :.&.............
00000010: 0001 0000 0a00 0000 db99 0be3 c3ca 0000  ................
00000020: 0100 0000 0c00 0000                      ........
$ pparse parse super.simg --depth 1 | cut -c1-150
node @1:0+41112 = 40003([["version", "1.0"], ["size", 1048576], ["block_size", 4096], ["chunks", 10], ["unset", 1007616], ["checksum", 3809188315]])
  entry = 40003([["index", 0], ["size", 1048576]])
    data @2:0+1048576
      node @2:0+1048576
  data @2:0+1048576
```

`3a ff 26 ed` is the mark. The numbers after it are version 1.0, the lengths of the two kinds of headers (28 and 12 bytes), and the size of a block, `1000`, which is 4,096. Then come 256 blocks in 10 chunks. A **chunk** has either bytes, or a value of 4 bytes that fills it, or it says that nothing was there. A small file stands for a disk of 1 MiB here, and pparse shows that disk as `data`.

*What are the bytes of a part where nothing was?* The image doesn't know, so the root says in `unset` how many there are. They read as zeros, which is what `simg2img` writes, too.

The names of the files don't tell you which kind you have, because both are called `.img`. The first four bytes do. `dev+android-sparse` leads to the disk inside, and if the image isn't sparse, leave out that step.

## Super: partitions that can grow

Older phones had a partition for `system` and one for `vendor`, whose sizes were set for good when the phone was built. When a new Android needed more room, there was none. Since Android 10 there is one large partition, **super**, with a list of **logical partitions** that can be changed. It is the same idea as LVM in the chapter about disks, and Linux even uses the same part of the kernel for it.

```console
$ pparse get 'super.simg#dev+android-sparse:/#dev+android-super:/' | grep '"index"' | cut -c1-150
  entry = 40003([["index", 1], ["name", "system_a"], ["size", 24576], ["group", "main_a"], ["slots", [0, 1]], ["attributes", ["readonly"]]])
  entry @2:327680+4096 = 40003([["index", 2], ["name", "vendor_a"], ["size", 4096], ["group", "main_a"], ["slots", [0, 1]], ["attributes", ["readonly"
  entry = 40003([["index", 3], ["name", "system_b"], ["size", 0], ["group", "main_b"], ["slots", [0, 1]], ["attributes", ["readonly"]]])
```

Each name ends with `_a` or `_b`. These are the two **slots**. A phone runs from one of them while an update is written into the other one, and then it changes over. If the new one doesn't start, it goes back. So one image can have two versions of the system. Here `system_b` is empty, as it usually is in a factory image.

`system_a` is in two pieces, and so it has a `data` of its own that pparse puts together.

## EROFS: the system is only read

What is in `system_a`? Until about 2021, ext4. A system partition is never written to, though, except by an update, and a file system that allows for changes wastes room for that. **EROFS**, the *enhanced read-only file system*, came from Huawei and is in Linux since 2019. It packs the files, and a file can be read from the middle without unpacking all of it.

It does so the other way round than SquashFS. There, 128 KB of a file are packed, and the result is as long as it happens to be. Here, as many bytes of the file are taken as fit *packed* into one block of 4,096 bytes. So a phone that wants one piece reads whole blocks and uses every byte of them.

```console
$ pparse get 'super.simg#dev+android-sparse:/#dev+android-super:/?id.name=system_a#ns+erofs:/' | grep ', "hello\|, "pieces' | cut -c1-120
  entry @3:1980+6 = 40003([["name", "hello.txt"], ["size", 6], ["mode", 416], ["uid", 100000], ["gid", 7], ["mtime", 171
  entry = 40003([["name", "pieces.json"], ["size", 3403], ["mode", 420], ["uid", 0], ["gid", 0], ["mtime", 1714566608],
  entry = 40003([["name", "docs/second"], ["size", 6], ["mode", 416], ["uid", 100000], ["gid", 7], ["mtime", 1714566608]
$ pparse get 'super.simg#dev+android-sparse:/#dev+android-super:/?id.name=system_a#ns+erofs:/hello.txt' --bytes
hello
```

This path has the whole way from the cable to the file. Some small files lie beside their inode and have a range. Others, like `pieces.json`, are packed, and pparse unpacks only the blocks that somebody reads.

## F2FS: what the user has

Flash memory can't overwrite a block, it has to erase a larger one first. **F2FS**, from Samsung, takes that into account and writes everything new to a new place, like a diary. It's what most phones have for `userdata`:

```console
$ pparse get 'userdata.simg#dev+android-sparse:/#ns+f2fs:/pieces.json' --bytes | head -c 60
{"pieces": [4, 5, 6, 7]}
```

A diary has a problem: where is the newest entry? Every inode has a number, and a table says where the inode with this number is now. From time to time F2FS writes down that all is well up to here, which is a **checkpoint**. There are two, written in turn, so if the power fails while one is written, the other is still good. pparse reads the newer one that is whole, and then what was written after it.

You won't often see it, though. On a real phone, user data is encrypted. If only the files are encrypted, pparse lists them with unreadable names and marks them. Phones that came with Android 11 or later usually encrypt the **metadata** as well, and then there is nothing to recognize: a copy of the partition is noise, and pparse says so by finding nothing.

## The images that start a phone

Before there is a file system, somebody has to load the kernel. That's the boot loader, and it wants a simple format. `boot.img` begins with a header of one page, and then its parts follow, each at the start of a page:

```console
$ xxd -l 48 boot.img
00000000: 414e 4452 4f49 4421 b80b 0000 0080 0010  ANDROID!........
00000010: 9c00 0000 0000 0011 0000 0000 0000 f010  ................
00000020: 0001 0010 0008 0000 0200 0000 5211 0016  ............R...
$ pparse parse boot.img --depth 1 | cut -c1-100
node @1:0+10240 = 40003([["variant", "boot"], ["version", 2], ["page_size", 2048], ["board", "toy"],
  entry @1:2048+3000 = 40003([["name", "kernel"], ["size", 3000]])
  entry @1:6144+156 = 40003([["name", "ramdisk"], ["size", 156]])
    node @1:6144+156
  entry @1:8192+636 = 40003([["name", "dtb"], ["size", 636]])
    node @1:8192+636
  area @1:0+2048 = 40003([["area", "header"]])
```

After `ANDROID!` is the length of the kernel, `bb8`, which is 3,000. The **ramdisk** is a small file system in memory with the first program that runs. It's a cpio archive, usually packed, like the one that starts any Linux:

```console
$ pparse get 'boot.img#ns+android-boot:/ramdisk#dat+gzip:/#ns+cpio:/init' --bytes
no program
```

The format has had five versions, and the parts have moved. Today `boot.img` often has just the kernel, the generic ramdisk is in `init_boot.img`, and what the maker of the phone adds is in `vendor_boot.img`, which can have several ramdisks:

```console
$ pparse parse vendor_boot.img --depth 1 | grep entry | cut -c1-120
  entry @1:6144+636 = 40003([["name", "dtb"], ["size", 636]])
  entry @1:4096+135 = 40003([["name", "vendor_ramdisk00"], ["size", 135], ["type", "platform"], ["label", ""]])
  entry @1:4231+140 = 40003([["name", "vendor_ramdisk01"], ["size", 140], ["type", "recovery"], ["label", "recovery"], [
  entry @1:10240+70 = 40003([["name", "bootconfig"], ["size", 70]])
```

## Who says that this is right?

All these images could have been changed by somebody. **Android Verified Boot** is there to notice. `vbmeta.img` has a hash for each partition, and is signed. The boot loader checks the signature with a key that is built into the phone:

```console
$ pparse parse vbmeta.img --depth 1 | grep ' node ' | cut -c1-130
  node @1:656+632 = 40003([["name", "vbmeta_system"], ["type", "chain"], ["rollback_index_location", 2], ["key_bits", 2048], ["key
  node @1:1288+200 = 40003([["name", "dtbo"], ["type", "hash"], ["size", 520], ["algorithm", "sha256"], ["salt", h'73616c7473616c7
  node @1:1488+256 = 40003([["name", "vendor"], ["type", "hashtree"], ["size", 1048576], ["algorithm", "sha256"], ["salt", h'73616
  node @1:1744+64 = 40003([["name", "cmdline"], ["type", "cmdline"], ["text", "dm=\"1 vroot none ro 1,0 2048 verity\""], ["flags",
```

There are three ways to vouch for a partition here. `dtbo` is small, so one `hash` covers all of it. For `vendor` that would take too long at each start, so it has a `hashtree`: a hash for each block, and hashes of these hashes, and so on up to a single one. A block is checked when it's read. `vbmeta_system` is a `chain`: another image with a key of its own is responsible.

A partition can have such data behind its own content, too, with a **footer** at the very end that says where. To pparse the image is still what it was, a boot image here. If you want to see it as a partition of verified boot, say so with `ns+avb`:

```console
$ pparse get 'recovery.img#ns+avb:/' | grep '^  [ae]' | cut -c1-100
  entry @1:0+10240 = 40003([["name", "image"], ["size", 10240]])
  entry @1:12288+512 = 40003([["name", "vbmeta"], ["size", 512]])
  area @1:20416+64 = 40003([["area", "footer"]])
```

> **Rule.** pparse shows hashes, keys and signatures, and verifies none of them. "It has a signature" doesn't mean "the signature is right".

To verify an image, use `avbtool` from Android, and the public key of the maker.

## Updates

An update that the phone loads itself is a ZIP, and nearly all of it is one member, `payload.bin`. It begins with `CrAU` and a list. For each partition the list says which operations make it: copy these bytes, unpack those, write zeros here.

```console
$ pparse hunt payload.bin
payload.bin                                     android_ota, sure
  boot                                          android_boot, sure
    kernel                                      linux-kernel-arm64-boot, named (Linux kernel ARM64 boot executable Image)
    ramdisk                                     gzip, sure
      (data)                                    cpio, sure
        pieces.json                             json, sure
    dtb                                         fdt, sure
  system                                        erofs, sure
    pieces.json                                 json, sure
  vbmeta                                        avb, sure
# 9 sure, 0 likely, 0 weak; 1 places looked at, 44844 bytes skipped
# 1 named by a catalog and not opened
$ pparse get 'payload.bin#dev+android-ota:/?id.name=system#ns+erofs:/hello.txt' --bytes
hello
```

pparse treats the list as a map. If you want one small file from `system`, only the operations that make its blocks are unpacked. The parts have to be stored in the ZIP without packing for a phone to load them bit by bit, so the path from the ZIP is just one step longer: `ota.zip#ns+zip:/payload.bin#dev+android-ota:/?id.name=system`.

There are two kinds, and `variant` in the root says which one you have. A `full` update has everything. An incremental one has only what changed, as in "take this block of the old version, and apply this patch". Without the old version, nobody can make a file of it. pparse lists the operations and says what they need. Look for the full update of the same version.

## What can go wrong

| What you see | What it means |
| --- | --- |
| Errors `truncated` in a super partition, about another device | The logical partitions lie on more than one. `--volumes` gives the others |
| The disk of a sparse image ends early | It was split, as fastboot does with large ones. `--volumes` gives the other parts, in their order |
| `system_b` is empty | Normal: the second slot is filled by the first update |
| Nothing is found in `userdata` | It's encrypted, or empty |
| A partition of an update has only errors | The update is incremental |

Not everything can be opened. Snapshots that an update leaves in super while it is applied (`-cow`) are listed as they are, and not applied. Files of the older kind of update, `system.new.dat.br`, aren't read. And the images for the chips of a certain maker, with a boot loader or the firmware of the modem, have formats of their own.

## Summary

The files are in `super.img`, mostly under a sparse layer, and `system_a` is a good place to begin. In it is an EROFS, or an ext4 on older phones. `boot.img` starts the phone, `vbmeta.img` vouches for the rest, and `payload.bin` has all of them in an update. A path goes through each layer by name, such as
`super.simg#dev+android-sparse:/#dev+android-super:/?id.name=system_a#ns+erofs:/hello.txt`.
