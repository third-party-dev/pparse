"""What the shared suites run on: the general formats, whose plugins are in this package. ``pparse-models`` has a ``cases.py`` of its own
in place of this one, and runs the same suites on the formats of models."""

import os
import zipfile

from tests import BUNDLES, fixture_path

#: The plugins that ``registry()`` of test_truncation puts together.
PLUGINS = ["json", "mbr", "gpt", "vfat", "exfat", "ext4", "erofs", "f2fs", "squashfs", "iso9660", "udf", "qcow2", "vmdk", "lvm", "fdt", "uimage", "uboot_env", "mtd", "ubi", "ubifs", "jffs2", "logfs", "yaffs2", "nand", "android_sparse", "android_super", "android_boot", "android_ota", "avb", "rtime", "rawcd", "cue", "dot", "cuda_fatbin", "macho", "pe", "elf", "flexbuffers", "java", "ubjson", "bson", "bytes", "xml", "deflate", "snappy", "latin1", "bzip2", "lz4", "lzo", "lzma", "ppmd", "rar", "sevenzip", "stream", "unrar", "mlir", "ocdbt", "msgpack", "zarr", "zstd", "gzip", "tar", "cpio", "gif", "flac", "tiff", "flatbuffers", "zip", "apk", "axml", "arsc", "dex", "pickle", "numpy", "protobuf", "hdf5"]

#: Names of parsers that are profiles, from the bundles in fixtures/bundles, of the protobuf plugin and of the flatbuffers plugin.
MESSAGES = ("protobuf", "onnx")
TABLES = ("tflite",)
#: What opens a file for a profile that is neither.
PLUGIN_OF = {"npz": "zip"}

#: test_truncation: (parser, fixture, up to this many bytes every prefix, then the boundaries at multiples of this). A line for a new fixture.
#: The Rust host has its own list, in rust/pparse-host/tests/truncation.rs.
CASES = [
    ("json", "mixed.json", 4096, 0),
    ("json", "duplicates.json", 4096, 0),
    ("json", "nested.json", 4096, 0),
    ("gzip", "single.gz", 4096, 0),
    ("gzip", "multi.gz", 4096, 0),
    ("gzip", "weights.tar.gz", 4096, 0),
    ("stream", "text.sz", 4096, 0),
    ("stream", "text.bz2", 4096, 0),
    ("stream", "text.lz4", 4096, 0),
    ("stream", "text.xz", 4096, 0),
    ("stream", "text.lzma", 4096, 0),
    ("stream", "text.zlib", 4096, 0),
    ("ocdbt", "ocdbt/manifest.ocdbt", 4096, 0),
    ("zarr", "zarr/zarr.json", 4096, 0),
    ("msgpack", "state.msgpack", 4096, 0),
    ("sevenzip", "files.7z", 4096, 0),
    ("sevenzip", "ppmd.7z", 4096, 0),
    ("rar", "rar5_odd.rar", 4096, 0),
    ("rar", "rar4_odd.rar", 4096, 0),
    ("rar", "rar5.rar", 300, 512),
    ("rar", "rar4.rar", 300, 512),
    ("tar", "ustar.tar", 600, 512),
    ("tar", "gnu.tar", 600, 512),
    ("tar", "pax.tar", 600, 512),
    ("tar", "weights.tar", 600, 512),
    ("gif", "media/tiny.gif", 1000, 0),
    ("flac", "media/tiny.flac", 1000, 0),
    ("tiff", "media/pages.tif", 1000, 0),
    ("tiff", "media/big-endian.tif", 1000, 0),
    ("tiff", "media/bigtiff.tif", 1000, 0),
    ("cpio", "cpio/newc.cpio", 1600, 0),
    ("cpio", "cpio/crc.cpio", 1600, 0),
    ("cpio", "cpio/odc.cpio", 1600, 0),
    ("cpio", "cpio/old-little.cpio", 1600, 0),
    ("cpio", "cpio/old-big.cpio", 1600, 0),
    ("cpio", "cpio/initramfs.img", 700, 512),
    ("apk", "android/tiny.apk", 1000, 0),
    ("apk", "android/odd.apk", 1000, 0),
    ("axml", "android/manifest.axml", 1000, 0),
    ("arsc", "android/resources.arsc", 1000, 0),
    ("dex", "dex/tiny.dex", 1000, 0),
    ("mbr", "disks/mbr.img", 600, 1024),
    ("gpt", "disks/gpt.img", 0, 1024),
    ("vfat", "disks/fat12.img", 600, 1024),
    ("vfat", "disks/fat32.img", 0, 1024),
    ("exfat", "disks/exfat.img", 600, 1024),
    ("iso9660", "disks/tiny.iso", 0, 1024),
    ("udf", "disks/tiny.udf", 0, 1024),
    ("qcow2", "disks/tiny.qcow2", 0, 256),
    ("vmdk", "disks/tiny.vmdk", 0, 256),
    ("fdt", "fdt/board.dtb", 4096, 0),
    ("uimage", "flash/multi.uimage", 4096, 0),
    ("android_boot", "boot/boot.img", 0, 512),
    ("android_boot", "boot/vendor_boot.img", 0, 512),
    ("android_boot", "boot/dtbo.img", 600, 0),
    ("avb", "boot/vbmeta.img", 2400, 0),
    ("android_ota", "boot/payload.bin", 1024, 1024),
    ("uboot_env", "flash/env.bin", 0, 32),
    ("fdt", "fdt/image.itb", 512, 64),
    ("vmdk", "disks/split-s001.vmdk", 0, 256),
    ("lvm", "disks/lvm-a.img", 0, 1024),
    ("lvm", "disks/lvm-b.img", 0, 1024),
    ("lvm", "disks/lvm-kinds.img", 0, 1024),
    ("ext4", "disks/ext4.img", 0, 1024),
    ("ext4", "disks/ext2.img", 0, 1024),
    ("squashfs", "disks/squashfs.img", 0, 256),
    ("erofs", "disks/erofs.img", 0, 1024),
    ("erofs", "disks/erofs-lz4.img", 0, 256),
    ("erofs", "disks/erofs-lzma.img", 0, 256),
    ("pickle", "sample-p0.pkl", 2000, 0),
    ("pickle", "sample-p2.pkl", 2000, 0),
    ("pickle", "sample-p4.pkl", 2000, 0),
    ("zip", "stored.zip", 4096, 0),
    ("zip", "deflated.zip", 4096, 0),
    ("zip", "descriptor.zip", 4096, 0),
    ("zip", "zip64.zip", 4096, 0),
    ("zip", "methods.zip", 4096, 0),
    ("zip", "sample.npz", 4096, 0),
    ("tflite", "tiny.tflite", 2000, 0),
    ("tflite", "external.tflite", 2000, 0),
    ("tflite", "metadata.tflite", 2000, 0),
    ("numpy", "matrix.npy", 4096, 0),
    ("numpy", "records.npy", 4096, 0),
    ("numpy", "objects.npy", 4096, 0),
    ("onnx", "plain.onnx", 4096, 0),
    ("onnx", "external.onnx", 4096, 0),
    ("protobuf", "config.pbtxt", 4096, 0),
    ("dot", "dot/undirected.gv", 100, 0),
    ("dot", "dot/grammar.dot", 700, 0),
    ("dot", "dot/onnx.dot", 700, 7),
    ("dot", "dot/fx.dot", 1200, 7),
    ("cuda_fatbin", "cuda_fatbin/tiny.fatbin", 4096, 0),
    ("macho", "macho/universal.dylib", 4096, 0),
    ("macho", "macho/tiny_be32.dylib", 4096, 0),
    ("macho", "macho/tiny.dylib", 4096, 0),
    ("pe", "pe/tiny32.dll", 4096, 0),
    ("pe", "pe/tiny.dll", 4096, 0),
    ("elf", "elf/gpu.so", 4096, 0),
    ("elf", "elf/extended.so", 4096, 0),
    ("elf", "elf/sectionless.so", 4096, 0),
    ("elf", "elf/tiny_be32.o", 4096, 0),
    ("elf", "elf/tiny.so", 4096, 0),
    ("java", "java/jdk.ser", 4096, 0),
    ("java", "java/handles.ser", 4096, 0),
    ("java", "java/custom.ser", 4096, 0),
    ("java", "java/external.ser", 4096, 0),
    ("java", "java/fields.ser", 4096, 0),
    ("ubjson", "ubjson/types.ubj", 4096, 0),
    ("bson", "bson/types.bson", 1024, 5),
    ("xml", "every.xml", 4096, 0),
    ("mlir", "mlir-resource-v6.mlirbc", 64, 0),
    ("mlir", "mlir-vhlo.mlirbc", 64, 0),
    ("hdf5", "compact.h5", 4096, 0),
    ("hdf5", "userblock.h5", 4096, 0),
    ("hdf5", "earliest.h5", 4096, 512),
    ("hdf5", "new-latest.h5", 4096, 1024),
]


def pair(plugin, fixture, beside=(), module=None):
    """test_two_host: a plugin and a fixture, the plugins that it hands data to, and the module of the same plugin in Python."""
    return (plugin, "pparse_plugin_" + plugin, module, fixture, [(p, "pparse_plugin_" + p) for p in beside])


PAIRS = [
    pair("conformance", "conformance/all.lrec", module="thirdparty.pparse.examples.conformance"),
    pair("json", "mixed.json"),
    pair("json", "nested.json"),
    pair("json", "duplicates.json"),
    pair("gzip", "single.gz", ["deflate"]),
    pair("gzip", "multi.gz", ["deflate"]),
    pair("rar", "rar5.rar", ["unrar"]),
    pair("rar", "rar4.rar", ["unrar"]),
    pair("rar", "rar5_odd.rar"),
    pair("rar", "rar4_odd.rar"),
    pair("pickle", "sample-p0.pkl"),
    pair("pickle", "sample-p2.pkl"),
    pair("pickle", "sample-p4.pkl"),
    pair("pickle", "sample-p5.pkl"),
    pair("zip", "methods.zip", ["deflate", "bzip2", "lzma", "zstd"]),
    pair("flatbuffers", "tiny.tflite"),
    pair("flatbuffers", "metadata.tflite"),
    pair("protobuf", "plain.onnx"),
    pair("protobuf", "external.onnx"),
    pair("hdf5", "new-latest.h5"),
    pair("hdf5", "earliest.h5"),
    pair("hdf5", "hdf5/filters.h5"),
    pair("hdf5", "hdf5/external.h5"),
    pair("hdf5", "hdf5/virtual.h5"),
    pair("stream", "text.sz", ["snappy"]),
    pair("stream", "text.bz2", ["bzip2"]),
    pair("stream", "text.lz4", ["lz4"]),
    pair("stream", "text.xz", ["lzma"]),
    pair("stream", "text.lzma", ["lzma"]),
    pair("stream", "text.zlib", ["deflate"]),
    pair("protobuf", "config.pbtxt"),
    pair("dot", "dot/undirected.gv"),
    pair("dot", "dot/grammar.dot"),
    pair("dot", "dot/onnx.dot"),
    pair("dot", "dot/fx.dot"),
    pair("cuda_fatbin", "cuda_fatbin/tiny.fatbin"),
    pair("macho", "macho/universal.dylib"),
    pair("macho", "macho/tiny_be32.dylib"),
    pair("macho", "macho/tiny.dylib"),
    pair("pe", "pe/tiny32.dll"),
    pair("pe", "pe/tiny.dll"),
    pair("elf", "elf/gpu.so"),
    pair("elf", "elf/extended.so"),
    pair("elf", "elf/sectionless.so"),
    pair("elf", "elf/tiny_be32.o"),
    pair("elf", "elf/tiny.so"),
    pair("java", "java/jdk.ser"),
    pair("java", "java/handles.ser"),
    pair("java", "java/custom.ser"),
    pair("java", "java/external.ser"),
    pair("java", "java/fields.ser"),
    pair("ubjson", "ubjson/types.ubj"),
    pair("bson", "bson/types.bson"),
    pair("xml", "every.xml"),
    pair("mlir", "mlir-empty-v0.mlirbc"),
    pair("mlir", "mlir-func-v1.mlirbc"),
    pair("mlir", "mlir-dense-v4.mlirbc"),
    pair("mlir", "mlir-resource-v6.mlirbc"),
    pair("mlir", "mlir-vhlo.mlirbc"),
    pair("msgpack", "state.msgpack"),
    pair("msgpack", "chunked.msgpack"),
    pair("zarr", "zarr/zarr.json", ["json", "zstd"]),
    pair("ocdbt", "ocdbt/manifest.ocdbt", ["zstd", "zarr", "json"]),
    pair("ocdbt", "orbax/manifest.ocdbt", ["zstd", "zarr", "json"]),
    pair("numpy", "matrix.npy"),
    pair("numpy", "records.npy"),
    pair("numpy", "objects.npy", ["pickle"]),
    pair("gzip", "weights.tar.gz", ["deflate", "tar", "json"]),
    pair("sevenzip", "files.7z", ["lzma", "json"]),
    pair("sevenzip", "ppmd.7z", ["ppmd", "json"]),
    pair("tar", "ustar.tar", ["gzip", "deflate", "json"]),
    pair("tar", "gnu.tar", ["gzip", "deflate", "json"]),
    pair("tar", "pax.tar", ["gzip", "deflate", "json"]),
    pair("tar", "weights.tar", ["gzip", "deflate", "json"]),
    pair("gif", "media/tiny.gif"),
    pair("flac", "media/tiny.flac"),
    pair("tiff", "media/pages.tif"),
    pair("tiff", "media/big-endian.tif"),
    pair("tiff", "media/bigtiff.tif"),
    pair("cpio", "cpio/newc.cpio", ["json"]),
    pair("cpio", "cpio/crc.cpio", ["json"]),
    pair("cpio", "cpio/odc.cpio", ["json"]),
    pair("cpio", "cpio/old-little.cpio", ["json"]),
    pair("cpio", "cpio/old-big.cpio", ["json"]),
    pair("cpio", "cpio/initramfs.img", ["gzip", "deflate"]),
    pair("mbr", "disks/mbr.img", ["zip", "json"]),
    pair("gpt", "disks/gpt.img", ["zip", "json"]),
    pair("vfat", "disks/fat12.img", ["json"]),
    pair("vfat", "disks/fat32.img", ["json"]),
    pair("exfat", "disks/exfat.img", ["json"]),
    pair("ext4", "disks/ext4.img", ["json"]),
    pair("ext4", "disks/ext2.img", ["json"]),
    pair("squashfs", "disks/squashfs.img", ["json", "deflate"]),
    pair("erofs", "disks/erofs.img", ["json"]),
    pair("erofs", "disks/erofs-lz4.img", ["json", "lz4"]),
    pair("erofs", "disks/erofs-lzma.img", ["json", "lzma"]),
    pair("ubi", "flash/chip.ubi", ["json"]),
    pair("ubifs", "flash/journal.ubifs", ["json", "deflate"]),
    pair("jffs2", "flash/used.jffs2", ["json", "deflate", "lzma", "lzo", "rtime"]),
    pair("yaffs2", "flash/used.yaffs2", ["json"]),
    pair("nand", "flash/chip.nand", ["json", "ubi"]),
    pair("android_sparse", "disks/tiny.simg", ["json", "tar"]),
    pair("android_sparse", "disks/f2fs.simg", ["f2fs", "json", "lz4", "lzo"]),
    pair("android_super", "disks/super.img", ["json", "tar"]),
    pair("iso9660", "disks/tiny.iso", ["deflate", "json"]),
    pair("udf", "disks/tiny.udf", ["json"]),
    pair("lvm", "disks/lvm-a.img", ["vfat", "json"]),
    pair("lvm", "disks/lvm-b.img", ["vfat", "json"]),
    pair("lvm", "disks/lvm-kinds.img", ["vfat", "json"]),
    pair("qcow2", "disks/tiny.qcow2", ["vfat", "json"]),
    pair("vmdk", "disks/tiny.vmdk", ["vfat", "json", "deflate"]),
    pair("vmdk", "disks/split.vmdk"),
    pair("fdt", "fdt/board.dtb"),
    pair("android_boot", "boot/boot.img", ["gzip", "json", "deflate", "cpio", "fdt"]),
    pair("android_boot", "boot/recovery.img", ["gzip", "json", "deflate", "cpio", "fdt", "avb"]),
    pair("android_boot", "boot/vendor_boot.img", ["gzip", "json", "deflate", "cpio", "fdt"]),
    pair("android_boot", "boot/dtbo.img", ["fdt"]),
    pair("avb", "boot/vbmeta.img"),
    pair("android_ota", "boot/payload.bin", ["android_boot", "erofs", "avb", "bzip2", "lzma", "zstd", "gzip", "deflate", "cpio", "json", "fdt"]),
    pair("uimage", "flash/multi.uimage", ["gzip", "json", "deflate", "fdt"]),
    pair("uboot_env", "flash/env.bin"),
    pair("fdt", "fdt/image.itb", ["gzip", "json", "deflate"]),
    pair("vmdk", "disks/split-s001.vmdk", ["vfat", "json"]),
    pair("rawcd", "disks/cd.bin", ["iso9660", "deflate", "json"]),
    pair("cue", "disks/cd.cue", []),
    pair("dex", "dex/tiny.dex", ["json"]),
    pair("axml", "android/manifest.axml", []),
    pair("arsc", "android/resources.arsc", []),
    pair("apk", "android/tiny.apk", ["deflate", "json", "axml", "arsc"]),
    pair("apk", "android/odd.apk", ["deflate", "json", "axml", "arsc"]),
    pair("zip", "stored.zip", ["deflate", "gzip", "tar", "json"]),
    pair("zip", "deflated.zip", ["deflate", "gzip", "tar", "json"]),
    pair("zip", "descriptor.zip", ["deflate", "gzip", "tar", "json"]),
    pair("zip", "zip64.zip", ["deflate", "gzip", "tar", "json"]),
    pair("zip", "sample.npz", ["numpy", "deflate", "gzip", "tar", "json"]),
]

#: test_probe and test_identify: the parser of each fixture.
FIXTURE_PARSERS = {
    "sample-p0.pkl": "pickle", "sample-p4.pkl": "pickle", "stored.zip": "zip", "deflated.zip": "zip", "descriptor.zip": "zip", "zip64.zip": "zip",
    "sample.npz": "npz", "mixed.json": "json", "nested.json": "json", "weights.tar": "tar", "weights.tar.gz": "gzip", "tiny.tflite": "tflite",
    "external.tflite": "tflite", "compact.h5": "hdf5", "new-latest.h5": "hdf5", "userblock.h5": "hdf5", "dense-v110.h5": "hdf5",
    "mlir-empty-v0.mlirbc": "mlir", "mlir-func-v1.mlirbc": "mlir", "mlir-func-v4.mlirbc": "mlir", "mlir-func-v6.mlirbc": "mlir",
    "mlir-dense-v4.mlirbc": "mlir", "mlir-dense-v6.mlirbc": "mlir", "mlir-resource-v3.mlirbc": "mlir", "mlir-resource-v6.mlirbc": "mlir",
    "mlir-unregistered-v6.mlirbc": "mlir", "mlir-locs-v6.mlirbc": "mlir", "mlir-vhlo.mlirbc": "mlir", "every.xml": "xml", "bson/types.bson": "bson",
    "ubjson/types.ubj": "ubjson", "java/fields.ser": "java", "java/external.ser": "java", "java/custom.ser": "java", "java/handles.ser": "java",
    "java/jdk.ser": "java", "elf/tiny.so": "elf", "elf/tiny_be32.o": "elf", "elf/sectionless.so": "elf", "elf/extended.so": "elf",
    "elf/gpu.so": "elf", "pe/tiny.dll": "pe", "pe/tiny32.dll": "pe", "macho/tiny.dylib": "macho", "macho/tiny_be32.dylib": "macho",
    "macho/universal.dylib": "macho", "cuda_fatbin/tiny.fatbin": "cuda_fatbin", "dot/fx.dot": "dot", "dot/onnx.dot": "dot", "dot/grammar.dot": "dot",
    "dot/undirected.gv": "dot", "config.pbtxt": "protobuf", "plain.onnx": "onnx", "external.onnx": "onnx", "matrix.npy": "numpy",
    "records.npy": "numpy", "objects.npy": "numpy", "model.safetensors": None, "model.safetensors.index.json": "json", "earliest.h5": "hdf5",
    "flax/orbax/_METADATA": "json",
    "disks/mbr.img": "mbr", "disks/gpt.img": "gpt", "disks/fat12.img": "vfat", "disks/fat32.img": "vfat", "disks/exfat.img": "exfat", "disks/ext4.img": "ext4", "disks/ext2.img": "ext4", "disks/squashfs.img": "squashfs", "disks/erofs.img": "erofs", "disks/f2fs.simg": "android_sparse", "boot/boot.img": "android_boot", "boot/recovery.img": "android_boot", "boot/vendor_boot.img": "android_boot", "boot/dtbo.img": "android_boot", "boot/vbmeta.img": "avb", "boot/payload.bin": "android_ota", "disks/erofs-lz4.img": "erofs", "disks/erofs-lzma.img": "erofs", "flash/chip.ubi": "ubi", "flash/journal.ubifs": "ubifs", "flash/used.jffs2": "jffs2", "flash/used.yaffs2": "yaffs2", "flash/chip.nand": "nand", "disks/tiny.simg": "android_sparse", "disks/split.0.simg": "android_sparse", "disks/split.1.simg": "android_sparse", "disks/super.img": "android_super", "disks/super-two.img": "android_super", "disks/squashfs-xz.img": "squashfs", "disks/tiny.iso": "iso9660", "disks/tiny.udf": "udf", "disks/tiny.qcow2": "qcow2", "disks/tiny.vmdk": "vmdk", "fdt/board.dtb": "fdt", "flash/multi.uimage": "uimage", "flash/env.bin": "uboot_env", "fdt/image.itb": "fdt", "disks/split.vmdk": "vmdk", "disks/split-s001.vmdk": "vmdk", "disks/split-s002.vmdk": "vmdk", "disks/lvm-a.img": "lvm", "disks/lvm-b.img": "lvm", "disks/lvm-kinds.img": "lvm", "disks/cd.bin": "rawcd", "disks/cd.cue": "cue", "dex/tiny.dex": "dex", "android/tiny.apk": "apk", "android/odd.apk": "apk", "android/manifest.axml": "axml", "android/resources.arsc": "arsc",
    "media/tiny.gif": "gif", "media/tiny.flac": "flac", "media/pages.tif": "tiff", "media/big-endian.tif": "tiff", "media/bigtiff.tif": "tiff",
    "cpio/newc.cpio": "cpio", "cpio/crc.cpio": "cpio", "cpio/odc.cpio": "cpio", "cpio/old-little.cpio": "cpio", "cpio/old-big.cpio": "cpio", "cpio/initramfs.img": "cpio",
}

#: test_tags: {(file, format): {tag: offsets}}, and the files that no tag finds although their format has some.
TAG_HITS = {
    ("stored.zip", "zip"): {"local": [0], "end": [99]}, ("descriptor.zip", "zip"): {"local": [0], "end": [120]}, ("zip64.zip", "zip"): {"local": [0], "end": [221]},
    ("sample-p2.pkl", "pickle"): {"proto2": [0]}, ("sample-p4.pkl", "pickle"): {"framed": [0]}, ("sample-p5.pkl", "pickle"): {"framed": [0]},
    # Two texts in the graph look like the beginning of a model, too.
    ("plain.onnx", "onnx"): {"producer": [0, 4697, 4723]}, ("external.onnx", "onnx"): {"producer": [0]},
    ("elf/gpu.so", "elf"): {"ident": [0, 144]}, ("pe/tiny.dll", "pe"): {"header": [128]}, ("macho/universal.dylib", "macho"): {"universal": [0], "little": [1024, 2048]},
    ("cpio/old-big.cpio", "cpio"): {"old-big": [0, 30, 78, 126, 174, 222, 274, 306, 342, 376, 412]},
    ("single.gz", "gzip"): {"member": [0]}, ("dot/grammar.dot", "dot"): {"strict": [69], "digraph": [76]},
    ("text.bz2", "stream"): {"bzip2": [0]}, ("text.lz4", "stream"): {"lz4": [0]}, ("text.sz", "stream"): {"snappy": [0]}, ("text.xz", "stream"): {"xz": [0]},
}
#: No mark at all, one that is not where the file starts, or a comment first.
UNTAGGED = {"disks/split.vmdk", "sample-p0.pkl", "userblock.h5", "dot/grammar.dot", "dot/undirected.gv"}

#: test_hunt_buried: {why a hunt does not find a file between foreign bytes: files}, or finds it as something else. All other files of CASES are found.
NOT_FOUND = {
    "text, or bytes that say nothing": {"mixed.json", "duplicates.json", "nested.json", "text.lzma", "text.zlib", "zarr/zarr.json", "state.msgpack", "sample-p0.pkl", "config.pbtxt",
                                        "dot/undirected.gv", "ubjson/types.ubj", "bson/types.bson"},
    "found as npz": {"sample.npz"},
    "a comment first": {"dot/grammar.dot"},
    "two findings: the archives, and the packed one behind them": {"cpio/initramfs.img"},
}
#: Files that are found, but nobody can say what is in them, and formats whose end leaves out what follows, mostly padding.
WEAK = set()
EARLY = {"squashfs", "dot"}

#: test_http, test_scan and test_sources: files of formats of every kind.
HTTP = ["mixed.json", "hdf5/external.h5", "matrix.npy", "weights.tar"]
SCAN = ["mixed.json", "matrix.npy", "stored.zip", "weka/logistic.model", "new-latest.h5", "hdf5/filters.h5", "sklearn/pipeline-p4.pkl"]
#: One of SCAN whose first level is less than all of it.
SCAN_DEEP = "hdf5/filters.h5"
GROWING = [("json", "mixed.json"), ("numpy", "matrix.npy"), ("java", "weka/logistic.model"), ("hdf5", "hdf5/external.h5"), ("pickle", "sklearn/pipeline-p4.pkl")]
#: test_web: the plugins, and the files that they read.
WEB = (("json",), ["mixed.json", "nested.json", "model.safetensors.index.json"])

#: test_codecs: the codecs, and streams of those that have no writer here.
CODECS = ("bzip2", "deflate", "latin1", "lz4", "lzo", "lzma", "ppmd", "rtime", "snappy", "unrar", "zstd")
CODEC_STREAMS = "codecs.json.zlib"

#: test_truncation: parsers that find their parts by offsets, so that a cut shows only in the parts; those whose files are whole without the zeros that fill them up; and those for which an empty file
#: is whole.
RANDOM_ACCESS = ("mbr", "gpt", "vfat", "exfat", "ext4", "erofs", "f2fs", "squashfs", "iso9660", "udf", "qcow2", "vmdk", "lvm", "android_sparse", "android_super", "android_ota", "tiff")
PADDED = ()
MAY_BE_EMPTY = ()


def ends_in_json(parser, data):
    """Can JSON be the end of the file, so that white space may follow?"""
    return parser == "json"


def fixture(name):
    with open(fixture_path(name), "rb") as f:
        return f.read()


def made(d):
    """{file name: expected parser} of files written to ``d``."""
    out = {}

    def add(name, data, parser):
        with open(os.path.join(d, name), "wb") as f:
            f.write(data)
        out[name] = parser

    def archive(name, members, parser):
        with zipfile.ZipFile(os.path.join(d, name), "w") as z:
            for m in members:
                z.writestr(m, b"x")
        out[name] = parser

    tf = fixture("tiny.tflite")
    archive("plain.pt", ["a.txt"], "zip")
    npz = fixture("sample.npz")
    add("arrays.zip", npz, "npz")
    add("cut.npz", npz[:60], "npz")
    add("cut-npz.zip", npz[:60], "zip")
    add("empty.npz", b"PK\x05\x06" + bytes(18), "npz")
    archive("mixed.npz", ["a.npy", "b.txt"], "zip")
    add("m.bin", tf, "tflite")
    # Nothing but its fields tells what this is.
    add("onnx.pb", fixture("plain.onnx"), "onnx")
    add("zeros", bytes(4096), None)
    with open(os.path.join(BUNDLES, "onnx.pb"), "rb") as f:
        add("schema.pb", f.read(), None)
    add("pieces.pb", fixture("tokenizer.model"), None)
    add("wrong.onnx", tf, "tflite")
    add("text.onnx", b"ir_version: 8", None)
    add("wrong.tflite", tf[:4] + b"XXXX" + tf[8:], None)
    add("lines.json", b'{"a":1}\n{"b":2}\n', "json")
    add("bad.json", b"{oops}", "json")
    add("cut.json", b'{"a": [1,', "json")
    add("rtf.doc", b"{\\rtf1 hi}", None)
    add("ini.cfg", b"[section]\na=1\n", None)
    add("empty.pt", b"", None)
    return out
