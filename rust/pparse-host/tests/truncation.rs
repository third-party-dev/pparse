//! The truncation suite on the Rust host (see `pparse-testing`), for the general formats. A new fixture is one line in `cases`.
//! `python/tests/cases.py` has the list of the Python host.

use pparse_testing::{Suite, empty, every_prefix};

static SUITE: Suite = Suite {
    plugins: &[
        (concat!(env!("CARGO_MANIFEST_DIR"), "/.."), &["json", "dot", "cuda_fatbin", "macho", "pe", "elf", "flexbuffers", "java", "ubjson", "bson", "bytes", "deflate", "gzip", "tar", "flatbuffers", "zip", "pickle", "numpy", "protobuf", "hdf5", "mlir", "ocdbt", "zarr", "zstd", "bzip2", "snappy", "latin1", "msgpack", "sevenzip", "lzma", "ppmd", "rar", "unrar", "xml"]),
    ],
    fixtures: concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures"),
    bundles: concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/bundles"),
    tmp: env!("CARGO_TARGET_TMPDIR"),
    tables: &["tflite"],
    messages: &["protobuf", "onnx"],
    random_access: &[],
    padded: &[],
    may_be_empty: &[],
    ends_in_json: |parser, _| parser == "json",
    cases: &[
        ("json", "mixed.json", 4096, 0),
        ("json", "duplicates.json", 4096, 0),
        ("json", "nested.json", 4096, 0),
        ("gzip", "single.gz", 4096, 0),
        ("gzip", "multi.gz", 4096, 0),
        ("gzip", "weights.tar.gz", 4096, 0),
        ("tar", "ustar.tar", 600, 512),
        ("tar", "gnu.tar", 600, 512),
        ("tar", "pax.tar", 600, 512),
        ("tar", "weights.tar", 600, 512),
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
        ("mlir", "mlir-resource-v6.mlirbc", 4096, 0),
        ("mlir", "mlir-vhlo.mlirbc", 4096, 0),
        ("hdf5", "compact.h5", 4096, 0),
        ("hdf5", "userblock.h5", 4096, 0),
        ("hdf5", "earliest.h5", 4096, 64),
        ("hdf5", "new-latest.h5", 4096, 64),
        ("ocdbt", "ocdbt/manifest.ocdbt", 4096, 0),
        ("zarr", "zarr/zarr.json", 4096, 0),
        ("msgpack", "state.msgpack", 4096, 0),
        ("sevenzip", "files.7z", 4096, 0),
        ("sevenzip", "ppmd.7z", 4096, 0),
        ("rar", "rar5_odd.rar", 4096, 0),
        ("rar", "rar4_odd.rar", 4096, 0),
        ("rar", "rar5.rar", 300, 512),
        ("rar", "rar4.rar", 300, 512),
    ],
};

#[test]
fn every_prefix_of_every_fixture() {
    every_prefix(&SUITE);
}

#[test]
fn no_empty_file_is_whole() {
    empty(&SUITE);
}
