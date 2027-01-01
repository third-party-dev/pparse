# pparse

Reads parts of files: a host in Rust and one in Python that give the same answers, the SDK for plugins, and plugins for codecs,
containers and general formats. The formats of machine learning models are in [pparse-models](../pparse-models/), whose plugins are
built against the SDK here; nothing here needs them.

Its Python package has the name of the first pparse's (`thirdparty-pparse`): never install both in one environment.

- `spec/` holds specifications, CDDL and shared test vectors.
- `c/include/` holds the C interface.
- `rust/` holds the Cargo workspace, with `plugins/` and `codecs/` for future crates.
- `python/thirdparty/pparse/` holds the Python host and SDK.
- `fixtures/` holds small fixtures and their generators (programs are encoded, as `FILENAME.KEY.xor`: `tools/xor_fixtures.py`), and `fixtures/bundles/` copies of two schema bundles of pparse-models, for the tests.
- `docs/formats/` holds what is known of each format, with sources and evidence: `FORMAT-<name>.md`.
- `docs/processes/` holds what is known of native plugins on Windows and macOS.
- `web/` holds the browser embedder and demo.
- `view/` holds [pparse-view](view/README.md), which shows a file in a terminal, in VS Code or in a window: a program of its own that uses pparse. Nothing of pparse may use it.
- `CHANGELOG.md` has what changed for users, by version.

This package builds alone, with Rust ([rustup](https://rustup.rs)), Python 3.9 or later and a C compiler: `./do build` here. The first time, it gets the version of Rust that
`rust/rust-toolchain.toml` names, and the crates. `./do` is `just` in Python, and lists the recipes; where `just` is installed, `just X` is the same. In yannt-ws, `./do run pparse X` does it from the top:

- `just build` and `just test`: the command and all plugins, native and as WebAssembly, in `rust/target`. If there is a `.config` ([buildconfig](buildconfig/README.md)), `just build` builds what it says;
- `just build-vsix` and `just build-app`: the extension for VS Code and the native app of pparse-view, in `dist/` (they need node; `view/build.sh --help`). The program `pparse-view` itself is in the normal build;
- `just build --debug`: debug builds, in `rust/target/debug`; `just show-built`: what is built, and whether it is older than its source;
- `just package`: archive, wheel and manual, in `dist/`;
- `just validate`: CDDL validation of every spec example (container, see `spec/README.md`);
- `just wasm-profile`: the WASM profile check (container, see `spec/wasm-profile.md`).

## Releasing

pparse and pparse-view have one version, which `just bump-version major|minor|patch|VERSION [--dry-run]` sets. The steps of a release are in the manual, in the chapter
["Releasing pparse"](docs/manual-next/chapters/developer/pparse-releasing.md), section "The ten steps" (`docs/manual-next/chapters/developer/pparse-releasing.md`).

## Building and testing

```sh
just test         # fast: build (native + wasm), Rust tests, Python tests (about 1-2 minutes warm)
just test-full    # adds the truncation sweeps, two-host runs, XML, replay (some minutes)
python3 tools/quick.py zip xml                    # only these plugins: build, their tests, sweeps and fuzzing (under a minute)
just fuzz inflate 60
```

While working on a parser, `tools/quick.py NAME` is enough; without a name it takes the plugins that changed since their tests passed, and
`host` stands for the tests of the hosts, `hunt` and `sources` for those of hunting and of memory. All tests are for the time before a release. A new plugin or profile whose name is not that of its tests has to be in the lists at the top of it.

The first two are `tools/test.sh [--full]`. `./do` finds cargo and gets the crates (`tools/rust.sh`); without it, they need cargo with the crates in its cache (`cargo fetch
--locked` in `rust`), the `wasm32v1-none` target (`rustup target add wasm32v1-none`), python3, `xmllint` (schema checks;
skipped without it), and nightly cargo-fuzz for the fuzz targets. wasmtime-py is optional: without it the Python host skips WASM plugins (the
Rust host runs them with wasmi). The tests take it from the wheel in the workspace's cache if it is not installed. Each skipped test is
named with its reason at the end. Python tests load the *release* plugins, so rebuild them (`./do build`) after changing a plugin; stale
`.so` files give confusing failures. Do not run two test runs at once: they rebuild and overwrite the same libraries.

Before a change of a host that should not change any answer, save what parse and scan print for all fixtures, and compare afterwards (half a
minute each, both hosts, with those of pparse-models if they are built):

```sh
python3 tools/baseline.py save outputs/baseline.json
python3 tools/baseline.py check outputs/baseline.json --keep outputs/different
```

`pparse hunt PATH...` says what begins where in files that no parser knows, such as an image of a disk, and in folders which files belong together (spec/hunting.md; its records:
spec/hunt-report.md; for users: `docs/manual-next/chapters/pparse/hunting.md`). In Rust it is
the cargo feature `hunt` of `pparse-host`, a default one (`HUNT` in the build menu leaves it out, with the plugin `hunt`). The host in Python always has it, and needs the plugin `hunt`; it gives the same bytes
and takes about 20 times as long (`python/thirdparty/pparse/hunt*.py`, `matcher.py`, `contents.py`, `catalog.py`). With `PPARSE_HUNT=$PWD/tools/pparse_python` in the environment, the tests of hunting and `tools/bury.py` use it. The plugin asks the host for places with a tag, asks
the plugins of the formats about each (their *judge step*, `Plugin::judge` in the SDK), and gives a node for each finding. A format has a judge step of its own, or its probe is asked
(`judge` in the manifest); without either, its tags give only the places that `--raw` lists. At the end the plugin says what the bytes that nothing explains resemble, from how often each value is there (`region.rs`). What it looks for are the `tags` of plugins and
profiles; those without the field get them from `magic`; `python/tests/test_tags.py` finds them in the fixtures (`TAG_HITS` and `UNTAGGED` in `cases.py`). `tools/bury.py` hides fixtures in foreign bytes and compares what is found, `PPARSE_FUZZ_SECONDS=60` makes the
random tests of the matcher and the judges go on for that long. In pparse-models, `tools/hunt_disk.py`
does the same with a disk image that it makes, `tools/hunt_chains.py` with a model behind up to five layers (disks, volumes, file systems, firmware), and `tools/hunt_speed.py` measures how fast a hunt is, and what it finds that isn't there.
`tools/hunt_memory.py` there hunts in the memory of a program that has models in it.

**The catalog** gives names to formats without a parser (spec/hunting.md, "The catalog"). `python/thirdparty/pparse/formats.pparse-catalog` is generated by `python3 tools/catalog/make_catalog.py` (`--check` only compares, `--report` says what was left out) from the
simple rules of libmagic, whose archive `--fetch` puts into the cache, and from `tools/catalog/own.toml`, where rows and better names of our own go. The host in Python reads that file, and the one in Rust has it inside if it was built with the cargo feature `catalog` (`HUNT_CATALOG` in the
build menu, which `HUNT` switches on). A `*.pparse-catalog` in a folder of plugins is taken, too: that of pparse-models is made from `tools/catalog.toml` there. `tools/catalog/try_frame.py` tries the recipe for the end of a format on real files: alone, with other bytes behind it, and cut. `frame_files.toml` beside it says where such files are from, and `--known --fetch` gets them into the cache. The license of libmagic is beside the tool (`LICENSE.libmagic`), and in `tools/licenses`, from where `tools/licenses.py` puts it into what is packaged, with those of the crates.

Bytes need not be in a file: a *source* gives them, a crate in `rust/sources` that is inside the binary or a program of its own (spec/source.md). `dump:` reads core files, and `process:PID` the memory of a program on Linux, which is halted meanwhile and goes on afterwards, also if pparse is killed. The tests make theirs with
`fixtures/generators/dumps.py` and `python/tests/memory_target.py`, and none is committed, since a dump has whatever was in memory.

A format built on another one is recognised by its own look at the file (`npz` over `zip`:
spec/identification.md, "The probe step"). A format that is JSON, XML, a protobuf message or a flatbuffer needs no parser, only a schema
bundle, which says how it is known and what its schema is (`spec/cddl/manifest.cddl`; pparse-models has many); `--parser NAME` overrides the choice.

`pparse get UNIPATH` opens one object and loads only what the path goes through (`spec/unipath.md`):

```sh
pparse get 'weights.tar.gz#dat+gzip:/#ns+tar:/config.json#ns+json:/a'                      # its tree
pparse get 'arrays.npz#ns+npz:/a.npy#ns+numpy:/data' --bytes > a.raw                        # one array
pparse get 'model.onnx#ns+onnx:/fc1.weight' --bytes > w.bin                                  # also from external data
pparse get 'model.tflite#ns+tflite:/serving_default_input:0'                                # a tensor of any subgraph
pparse get 'model.h5#ns+hdf5:/model_weights/dense'
```

In Python: `Resolver(driver, open_file).get(path)` in `thirdparty/pparse/unipath.py`.

Protobuf as text is read without a schema or with one. A string over 1 MiB has a place in the file but no value. The text form of ONNX is not read. XML has to be UTF-8; entities that the document declares are not expanded, and
nothing outside the file is fetched. 

```sh
pparse get 'net.bin#ns+bytes:'                                                             # a file of no format: only how long it is
pparse get 'model.bson#ns+bson:/model/layers'                                                 # trees without a schema: BSON, UBJSON and FlexBuffers
pparse get 'model.ubj#ns+ubjson:/learner/objective'
pparse get 'net.flexbuffers#ns+flexbuffers:/layers'                                          # nothing says that it is one, so a path has to
pparse get 'libmodel.so#ns+elf:/__tvm_params__data_ndarray' --bytes                          # what a symbol stands for; so in PE and Mach-O
pparse get 'model.dll#ns+pe:/__tvm_dev_mblob' --bytes
pparse get 'libmodel.dylib#ns+macho:/arm64#ns+macho:/___tvm_dev_mblob' --bytes               # in a file for several processors
pparse get 'libmodel.so#ns+elf:/.nv_fatbin#ns+cuda_fatbin:/2-80'                             # code for a GPU: its kind and where it is
pparse get 'net.joblib#ns+pickle:/1/layers_'                                                 # what joblib and pickle write; nothing of it is run
```

A source can be a URL: `pparse parse http://host/model.safetensors` and `pparse get 'http://host/m.h5#ns+hdf5:/w'` read only the byte
ranges they need (HTTP `Range`), and files beside it (HDF5 external pieces, shards) come from the same server. The Python host reads
`http:` and `https:`; the Rust host reads `http:` only (it has no TLS) and says so for `https:`.

**pparse in a browser.** `rust/pparse-web` is the host core (store, driver, scanner) compiled to `wasm32v1-none`, 412 KiB. The
embedder supplies its platform layer through imports: the bytes of the source, and the plugins. `web/pparse.mjs` is that embedder
in JavaScript. It runs each WASM plugin context as a fresh instance, as the native host does, but without fuel. To try it:
1. `web/build.sh OUT [PLUGIN.wasm...]` builds the host and the json plugin, and copies the demo and the other plugins next to them.
   `just web OUT` in pparse-models does it with safetensors.
2. `python3 -m http.server -d OUT` serves the folder.
3. Open `demo.html` and pick a file. It is parsed in a Worker and nothing is uploaded.

Run by node, the same code gives a binary dump byte for byte equal to the native host's (`python/tests/test_web.py`). Only the
file source is supported so far: derived sources (codecs) and bundle profiles are not wired in.

**Plugins linked into the host.** Native plugins can be linked into the binary, which then finds them with no `--plugins`
(plan 8.8). `rust/tools/static/link.sh OUT json safetensors` builds each plugin as a static library, partially links it into
`OUT/<id>.o`, and leaves `pparse_plugin_v1_<id>` as its only global symbol, so plugins cannot collide whatever language they are
written in. Each COMDAT group gets a signature of its own. Then build:

    PPARSE_STATIC=OUT/json.o:OUT/safetensors.o cargo build --release -p pparse-host --features static-plugins

- **How the host finds them.** pparse-sdk puts a pointer to each plugin's entry in the section `pparse_plugins`, and the host walks it
  between `__start_pparse_plugins` and `__stop_pparse_plugins`.
- **Precedence.** A plugin in a `--plugins` directory takes the place of a linked one with the same id.
- **Platforms.** ELF only so far (yannt-3ib8).

**Plugins from a remote store.** `--remote URL` (repeatable) adds a store on a web server, such as an S3 bucket with public
objects. Its root has `pparse-index.txt`, one line per file: `<sha256> <size> <path>`. Write it with
`python3 -m thirdparty.pparse.remote DIR > DIR/pparse-index.txt`.
- **Caching.** Each scan fetches the index and only the files whose hash the cache (`--remote-cache DIR`, default
  `~/.cache/pparse/remote`) does not hold. It verifies each file against its hash, and searches the mirror after the directories.
- **Trust.** A store is untrusted: only its WASM plugins and bundles are used, and native libraries and RPC descriptors are skipped
  with the reason. `--remote-trusted URL` marks a store trusted. A TLS certificate does not make the files trusted, and
  neither do signatures (next).
- **Protocols.** The Rust host reads `http:` stores only, and the server must serve byte ranges. The Python host reads `https:` too.

**Signed plugins.** A signature is a file `<name>.sig` beside a plugin, bundle or RPC descriptor, made with OpenSSH:

    ssh-keygen -Y sign -n pparse-plugin -f KEY json.wasm            # writes json.wasm.sig
    echo "me@example.org $(cat KEY.pub)" > trusted                  # who may sign: allowed_signers, see ssh-keygen(1)
    pparse parse FILE --plugins DIR --signers trusted

- **Keys for each source.** `--signers FILE` is about the `--plugins` or `--remote` before it. Before any of them, it is about every
  source without keys of its own.
- **What is refused.** A file whose signature is not good is skipped with the reason, before anything of it runs. A file without a
  signature is still used, so someone who can change the folder can take the signature away: `--require-signatures` refuses
  those too.
- **What is covered.** The files of a bundle, through the digests in it. The program of an RPC descriptor needs a signature of its own if
  the descriptor gives a path to it; files that its arguments name are not checked.
- **Without a network.** A remote store with keys is used from the cache if its index cannot be fetched. Every file then needs a good
  signature. Put the `.sig` files into the store before writing its index.
- **Trust stays as it is.** Native and RPC plugins of a store still need `--remote-trusted`.
- **Who verifies.** The Rust host runs `ssh-keygen` (OpenSSH 8.2 or later; the cargo feature `plugin-signatures`, on by default; without
  it the host has no such code). The Python host uses the package `cryptography` for plain Ed25519 keys if it is installed, else
  `ssh-keygen`. Without either, signed files of a source with keys are refused as not checkable.

**Plugins built into the host.** `PPARSE_EMBED=DIR cargo build --release -p pparse-host` builds every `.wasm` plugin, schema bundle and
bundle data file under DIR into the binary. It then needs no `--plugins` (`pparse plugins` lists them), and a plugin in a directory given
with `--plugins` takes the place of an embedded one with the same id. Native and RPC plugins cannot be embedded. The Python host does
the same with the files of the package folder `thirdparty/pparse/embedded`. Embedded bundles are verified against their digests like
files.

`pparse scan DIR` identifies and loads every file under a directory, a store per file, and prints a line for each: path,
parser, state, nodes, bytes the store holds, depth reached. `--jobs N` scans N files at once; the lines do not change. With
`--memory-cap BYTES` each file is parsed a level deeper at a time, afresh, and the deepest level whose store stays within the cap is
kept (`capped`). A format whose root alone holds more (the header of a safetensors file, a pickle) is reported `over the cap at its
root`. The last line gives the largest store kept, the files over the cap and the peak RSS. Two sparse safetensors files of 3 and
5 GiB scan in 0.3 s and 37 MiB of RSS, since only their headers are read. The Python host has the command too, with
`-` for the bytes that a store holds and without `--memory-cap`.

Object streams of Java (`java`) have the classes first, then what was written; data that a class wrote itself is under `$CLASS`. What an export of a PE or Mach-O file stands for has no length there: it goes up to the end of
the section. Compressed GPU code is listed but not unpacked.

XML: `pparse parse FILE --dump xml [--fidelity index|values|resume]`, `pparse xml DUMP.bin` and
`pparse xml DOC.xml` on both hosts; schema `spec/pparse-2.xsd`, generated from the CDDL by
`python3 tools/xsd/make_xsd.py`.

## The manual

`docs/manual-next` has the pparse book. `./do docs` builds it into `outputs/manual` as PDF, EPUB and web pages; `TARGETS=llms ./do docs` makes one Markdown file, for a language model.
It calls the program `docpub`, which has to be in the `PATH` or in the variable `DOCPUB`. If that's missing, the command says how to get it. How to add a chapter is in `docs/README.md` of yannt-ws.

## Plugin backends: throughput

`tools/bench/backends.py` runs the same parses with the plugins built as native libraries and as WASM modules. It checks that every
backend gives the same output, byte for byte, and reports the median of 5 runs of the release host (yannt-ewzu). The inputs come from
`--make`:
- **json**: `parse` of 19.7 MB of JSON;
- **safetensors**: `parse` of a header of 20,000 tensors;
- **deflate**: `get FILE#dat+gzip:/ --bytes` of 48 MiB gzipped to 22.4 MB.

Machine: AMD Ryzen AI 9 HX 370 (24 threads), Linux, otherwise idle, 2026-12-25.

| case | input | native s | native MB/s | wasmi s | wasmi MB/s | wasmi / native |
|---|---:|---:|---:|---:|---:|---:|
| json | 19.7 MB | 4.667 | 4.2 | 22.257 | 0.9 | 4.8× |
| safetensors | 3.0 MB | 0.808 | 3.8 | 3.831 | 0.8 | 4.7× |
| deflate | 22.4 MB | 2.007 | 11.1 | 46.663 | 0.5 | 23× |

- **What the times include.** They cover the whole host (store, dump) as well as the plugin. The parsers lose about 5× in wasmi, an
  interpreter. A codec loses about 23×, since nearly all of its time is in the plugin's inner loop.
- **Recommendation for now:**
  - native plugins where they are trusted, which is the default for the bundled ones;
  - wasmi for plugins that are not trusted;
  - codecs native whenever possible.
- **wasmtime (runtime with Pulley or precompiled native code, and the JIT; yannt-m031) is not measured yet.** Its crates are not in
  the offline cargo cache, and adding them is a dependency the user has to approve. Its rows will be added here when it is built.

## Codecs and archives

| Files | Parser | Codecs |
| --- | --- | --- |
| `.gz .tgz`, `.sz .zst .bz2 .lz4 .xz .zlib .lzma` | `gzip`, `stream` | `deflate snappy zstd bzip2 lz4 lzma` |
| `.zip .tar .cpio .7z .rar` | `zip tar cpio sevenzip rar` | the same, and `ppmd unrar` |
| pictures and sounds (`.gif .tif .tiff .flac`), so that a hunt knows where they end | `flac gif tiff` | |
| `.apk .aab .apks .xapk .apex .aar` | `apk` | `deflate` |
| `.dex` | `dex` | |
| updates of Android (`payload.bin`) | `android_ota` | `bzip2 lzma zstd` |
| images of disks (`.img .raw .dd`), and volumes of LVM | `gpt mbr android_super lvm` | |
| what starts Android (`boot.img`, `vendor_boot.img`, `dtbo.img`), and its verified boot (`vbmeta.img`) | `android_boot avb` | |
| disks of virtual machines (`.qcow2 .qcow .vmdk`), and images for fastboot | `android_sparse qcow2 vmdk` | `deflate zstd` |
| device trees (`.dtb .dtbo`), and FIT images of U-Boot (`.itb`) | `fdt` | |
| images and environments of U-Boot, and dumps of flash chips (`.ubi`, `.nand`) | `uimage uboot_env mtd nand ubi` | |
| images of discs (`.iso`), with whole sectors (`.bin .img`), and `.cue` | `iso9660 rawcd cue` | `deflate` |
| file systems, in a partition or by themselves | `erofs exfat ext4 f2fs iso9660 jffs2 logfs squashfs ubifs udf vfat yaffs2` | `deflate lz4 lzma zstd` for EROFS, `lz4 lzo zstd` for F2FS, `deflate lz4 lzma lzo zstd` for SquashFS, `deflate lzo zstd` for UBIFS, `deflate lzma lzo rtime` for JFFS2 |
| `.arsc`, and the `.xml` in an Android package | `arsc axml` | |

Members of zip files can also be packed with bzip2, LZMA, zstd and xz. Not supported, and listed with an error: encrypted files, files split over volumes, BCJ2 and Deflate64 in 7z, the packing of RAR 7 and
of RAR before 2.9. Every codec passes the tests of `python/tests/test_codecs.py`: what it decodes against another tool, in small steps,
from saved state, cut at every byte, and damaged. `python3 tools/fuzz_codecs.py` damages more of them at random (needs the debug build).

Each plugin as WASM (`python3 tools/wasm_sizes.py` after the release build):

<!-- wasm sizes: tools/wasm_sizes.py -->
| Plugin | Kind | KB | KB with gzip |
| --- | --- | --- | --- |
| bzip2 | codec | 87 | 35 |
| deflate | codec | 72 | 28 |
| lz4 | codec | 85 | 33 |
| lzma | codec | 118 | 49 |
| lzo | codec | 80 | 31 |
| ppmd | codec | 95 | 37 |
| rtime | codec | 79 | 31 |
| snappy | codec | 83 | 33 |
| unrar | codec | 125 | 50 |
| zstd | codec | 103 | 41 |
| android_boot | parser | 183 | 69 |
| android_ota | parser | 163 | 61 |
| android_sparse | parser | 156 | 58 |
| android_super | parser | 179 | 66 |
| apk | parser | 250 | 96 |
| arsc | parser | 164 | 62 |
| avb | parser | 182 | 69 |
| axml | parser | 149 | 56 |
| bson | parser | 114 | 43 |
| bytes | parser | 93 | 35 |
| cpio | parser | 136 | 51 |
| cuda_fatbin | parser | 103 | 38 |
| cue | parser | 133 | 49 |
| dex | parser | 131 | 51 |
| dot | parser | 118 | 44 |
| elf | parser | 129 | 50 |
| erofs | parser | 249 | 95 |
| exfat | parser | 230 | 84 |
| ext4 | parser | 317 | 112 |
| f2fs | parser | 315 | 113 |
| fdt | parser | 183 | 69 |
| flac | parser | 111 | 42 |
| flatbuffers | parser | 172 | 66 |
| flexbuffers | parser | 113 | 43 |
| gif | parser | 107 | 40 |
| gpt | parser | 156 | 59 |
| gzip | parser | 100 | 39 |
| hdf5 | parser | 307 | 109 |
| hunt | parser | 292 | 98 |
| iso9660 | parser | 253 | 94 |
| java | parser | 128 | 48 |
| jffs2 | parser | 285 | 96 |
| json | parser | 117 | 53 |
| latin1 | parser | 99 | 37 |
| logfs | parser | 165 | 62 |
| lvm | parser | 254 | 93 |
| macho | parser | 124 | 47 |
| mbr | parser | 159 | 58 |
| mlir | parser | 194 | 72 |
| msgpack | parser | 122 | 46 |
| mtd | parser | 171 | 64 |
| nand | parser | 171 | 64 |
| numpy | parser | 105 | 42 |
| ocdbt | parser | 122 | 45 |
| pe | parser | 119 | 45 |
| pickle | parser | 166 | 70 |
| protobuf | parser | 201 | 85 |
| qcow2 | parser | 162 | 61 |
| rar | parser | 130 | 50 |
| rawcd | parser | 185 | 70 |
| sevenzip | parser | 139 | 53 |
| squashfs | parser | 217 | 81 |
| stream | parser | 101 | 40 |
| tar | parser | 118 | 45 |
| tiff | parser | 120 | 45 |
| ubi | parser | 165 | 62 |
| ubifs | parser | 274 | 98 |
| ubjson | parser | 113 | 43 |
| uboot_env | parser | 183 | 70 |
| udf | parser | 275 | 100 |
| uimage | parser | 174 | 66 |
| vfat | parser | 228 | 83 |
| vmdk | parser | 174 | 66 |
| xml | parser | 96 | 37 |
| yaffs2 | parser | 247 | 89 |
| zarr | parser | 147 | 64 |
| zip | parser | 122 | 47 |
<!-- end -->


The [pparse-view README](view/README.md) describes the native Explorer, terminal
Explorer and scripting interface. The Explorer projects the existing parse store
in the view crate. Its session protocol supports paged namespace entries,
locating an entry and address breadcrumbs.
