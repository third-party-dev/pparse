# From a disk image to a file in it

A colleague hands you the disk of a virtual machine and says: "There's a model on it somewhere." In this chapter we find it, get one tensor out of it, and write down where it was. Nothing is mounted, nothing is unpacked, and nobody needs to be root. The chapters about disks, firmware and file systems explain each layer. Here we go through all of them at once.

> **The question.** You have `server.qcow2`. How do you get from it to a file, what does it look like if a part is missing, and what can't pparse open?

## From the outside in

When a computer reads a file, it asks one layer, which asks the next one, down to the disk. An image has the same layers, and you meet them the other way round:

| Layer | Its question | Examples | In a path |
| --- | --- | --- | --- |
| Image | Which bytes of the disk are in this file, and where? | QCOW2, VMDK, sparse images | `dev+qcow2`, `dev+vmdk`, `dev+android-sparse` |
| Table | Where does each part begin? | MBR, GPT, the text on a flash chip | `dev+mbr`, `dev+gpt`, `dev+mtd` |
| Volumes | Which pieces make one disk for the layer above? | LVM, UBI, Android's super partition | `dev+lvm`, `dev+ubi`, `dev+android-super` |
| File system | Which blocks are `srv/model.safetensors`? | FAT, ext4, SquashFS | `ns+vfat`, `ns+ext4`, `ns+squashfs` |
| File | What do these bytes mean? | ZIP, safetensors | `ns+zip`, `ns+safetensors` |

Few disks have all of them. A memory card has a table and a file system, and a CD only a file system. Some have a layer twice: a file on a disk can be the image of another disk.

`dev+` is for what looks like a disk again, and `ns+` for what has names in it. That's all you need to read a long path.

## The quick way: let pparse look

`server.qcow2` was made by a script for this chapter. It has 99 KB, where a real one has gigabytes, and it's built like the disk of an ordinary Linux server. The cheapest look is a hunt:

```console
$ pparse hunt server.qcow2
server.qcow2                                    qcow2 (qcow2), sure
  (part 0)                                      gpt, sure
    (part 2)                                    lvm, sure
      vg0/root                                  ext4, sure
        srv/model.safetensors                   safetensors, sure
      vg0/data                                  only the first 262144 bytes: the data is truncated
        large.safetensors                       safetensors, sure
    group: (part 2): lvm, with 0 of 1 file
      diskB0-0000-0000-0000-0000-0000-000000: missing
# 6 sure, 1 likely, 1 weak; 1 places looked at, 101376 bytes skipped
# 1 are not shown: --all shows all
```

Read it by its indentation. The image has a disk in it, *(part 0)*, which has a GPT. Its second partition belongs to LVM, and there are two volumes, `vg0/root` and `vg0/data`. In the first one is `srv/model.safetensors`, "sure".

For many questions you're done here. With `--paths`, a hunt also prints the path of each thing it found, ready to be copied. The other volume has a problem, to which we come back.

## The same by hand

A hunt shows what's worth finding. If you want to see how it gets there, open one layer after the other. pparse prints everything that is below a step, so here is only the first line of each answer:

```console
$ pparse get 'server.qcow2#dev+qcow2:/' --bytes | head -c 512 | tail -c 2 | xxd
00000000: 55aa                                     U.
$ pparse get 'server.qcow2#dev+qcow2:/#dev+gpt:/?id.index=2' | head -n 1 | cut -c1-120
entry @2:24576+294912 = 40003([["index", 2], ["guid", "a3c1f0de-93b7-4c55-b0a1-7e4f2d9c6812"], ["type", "0fc63daf-8483-4
$ pparse get 'server.qcow2#dev+qcow2:/#dev+gpt:/?id.index=2#dev+lvm:/?id.name=vg0/root' | head -n 1 | cut -c1-120
entry @2:40960+131072 = 40003([["index", 1], ["name", "vg0/root"], ["uuid", "volume-root-0000-0000-0000-0000-000000"], [
$ pparse get 'server.qcow2#dev+qcow2:/#dev+gpt:/?id.index=2#dev+lvm:/?id.name=vg0/root#ns+ext4:/srv/model.safetensors' | head -n 1 | cut -c1-120
entry @2:63488+4144 = 40003([["name", "srv/model.safetensors"], ["size", 4144], ["mode", 420], ["uid", 0], ["gid", 0], [
```

The first command asks for the disk inside of the image and shows the end of its first sector: `55 aa`, the mark of a partition table. From then on each command adds one step, and pparse shows the entry it leads to. Without `--bytes` you see what the layer says about a part: its size, its name, its owner.

*Where do you get the next step from?* From the tree of the step before. The type of the partition is `linux`, which says little, but pparse looks at the bytes, not at the type. The names of the volumes are in the metadata of LVM, and the names of the files in the directories of ext4.

One more step, and we're at the numbers:

```console
$ pparse get 'server.qcow2#dev+qcow2:/#dev+gpt:/?id.index=2#dev+lvm:/?id.name=vg0/root#ns+ext4:/srv/model.safetensors#ns+safetensors:/bias'
tensor @2:67624+8 = 40003([["name", "bias"], ["dtype", "F32"], ["shape", [2]], ["data_offsets", [4000, 4008]], ["nbytes", 8]])
$ pparse get 'server.qcow2#dev+qcow2:/#dev+gpt:/?id.index=2#dev+lvm:/?id.name=vg0/root#ns+ext4:/srv/model.safetensors#ns+safetensors:/bias' --bytes | xxd
00000000: 0000 003f 0000 80be                      ...?....
```

That is 0.5 and -0.25. To answer, pparse didn't put together any of the disks. It asked each layer where these 8 bytes are, and read them there. So the size of the disk hardly matters. What counts is how many files it has.

The path is also what you write into your report. Whoever has the same image gets the same 8 bytes from it.

## When a piece is missing

Now to the other volume. The hunt said that its data is truncated, and that another disk is missing. The entry says it, too:

```console
$ pparse get 'server.qcow2#dev+qcow2:/#dev+gpt:/?id.index=2#dev+lvm:/?id.name=vg0/data' | head -n 2 | cut -c1-120
entry = 40003([["index", 2], ["name", "vg0/data"], ["uuid", "volume-data-0000-0000-0000-0000-000000"], ["size", 262144],
  ! truncated: 147456 of 262144 bytes are on the volume diskB0-0000-0000-0000-0000-0000-000000, which is not here (--vol
$ pparse get 'server.qcow2#dev+qcow2:/#dev+gpt:/?id.index=2#dev+lvm:/?id.name=vg0/data#ns+ext4:/large.safetensors#ns+safetensors:/bias' --bytes | xxd
pparse: only 0 of 8 bytes are there: these bytes are on the volume diskB0-0000-0000-0000-0000-0000-000000, which is not here (--volumes gives it)
```

The machine had two disks, and `vg0/data` is on both. The beginning of the volume is on the disk that we have. So pparse can list its files, and can say what the model has in it, but the tensor `bias` is at the end of the model, and that is on the other disk.

This is the rule for every layer: what's missing is an error, and never zeros. Zeros would look like a model whose weights are zero, and you'd have no reason to doubt it.

You ask your colleague, and get `server-2.img`. Name it with `--volumes`:

```console
$ pparse get 'server.qcow2#dev+qcow2:/#dev+gpt:/?id.index=2#dev+lvm:/?id.name=vg0/data#ns+ext4:/large.safetensors#ns+safetensors:/bias' --volumes server-2.img --bytes | xxd
00000000: 0000 003f 0000 80be                      ...?....
```

The same option helps in all of these cases:

| What is missing | How you notice | What to give |
| --- | --- | --- |
| A disk of an LVM group | The error names the UUID of the disk. A hunt through a folder finds disks that belong together | The other disks, in any order |
| The image that a QCOW2 or VMDK is built on | `backing_file` has its name, and the bytes from it are an error | That image, and the one below it, if it has one |
| An extent of a VMDK | The error names the files | All files, in the order of the text |
| The other parts of a split sparse image | The disk ends early | The other parts |
| The end of the image itself | Errors say `truncated` | Nothing helps: copy it again |

pparse never opens another file because an image names it. The name comes from whoever made the image, and might be that of any file on your computer.

> **Rule.** An image may say which file it needs. You decide which one it gets.

## What isn't in any file

A disk has more on it than its files: blocks that nobody uses, the rest of a block behind the end of a file, gaps between partitions. A deleted model is still there until something else is written over it.

A hunt goes through those places as well, and shows them as `(gap ...)`. There's no table that says where such a file is, so it can only be found if it has a shape of its own and lies in one piece. The report calls such things "likely" where it would call a file "sure". The chapter "What's in this heap?" explains the difference.

## What pparse can't open

- **What is encrypted:** LUKS, BitLocker, FileVault, and the user data of phones. What is behind the encryption looks like noise. Open it with the tools of its system, and give pparse the result.
- **Other file systems:** NTFS, Btrfs, XFS, ZFS, HFS+ and APFS. Hunts know the marks of some of them and give their name. Files in them can still be found by their own marks, if they're in one piece.
- **Other images and layers:** VHD, VHDX and VDI, the disks of Linux's own RAID (`md`), and Windows' dynamic disks. For the images, `qemu-img convert` makes a QCOW2.
- **A lost disk of a RAID 5 or 6.** pparse doesn't work out missing bytes from the parity.
- **The disk of a running system.** It changes while you read it. Make an image first, best while the system is off.

## Summary

An image has up to five layers: the image itself, a table, volumes, a file system, and the files. In a path, each is a step, `dev+` for disks and `ns+` for names. `pparse hunt` goes through all of them by itself, and by hand you take one step at a time with `pparse get`. If a part is missing, its bytes are an error, and `--volumes` gives what you have. What
is encrypted, or in a file system that pparse doesn't know, stays closed, apart from what a hunt can see from outside.
