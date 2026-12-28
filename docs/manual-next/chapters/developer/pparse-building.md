# Building pparse

From 1908 until the early 1940s, you could order a house from the Sears catalog. You picked one of several hundred designs, sent the money, and a train brought the pieces: between 10,000 and 30,000 of them, with a book that said how they went together. The beams had a letter and a number stamped on the end. By the company's own count, more than 70,000 houses were sold like this.

The catalog was where the decisions were made. By the time the train arrived, it was carpentry.

pparse has a catalog too. Together with pparse-models, the package with the formats of models, it comes in more than 80 pieces, and you can build it with all of them or with four. But the first time, order the standard house.

> **The question.** You have the source code. How do you get a program that runs? And how do you get one that has just the parts you need, in one file that you can take along?

## What you need

| For | You need |
| --- | --- |
| the program and its plugins | Rust, installed with `rustup` |
| the Python host and the tests | Python 3 |
| checks of the XML form | `xmllint`, or those checks are skipped |
| making schema bundles again | `flatc` and `protoc` |
| fuzzing | a nightly Rust and `cargo-fuzz` |

You don't have to choose a version of Rust. The file `rust/rust-toolchain.toml` names one, 1.95.0 at the time of writing, along with the target for WebAssembly. `rustup` reads it and fetches what's missing the first time you build.

**The short way** is one command in `packages/pparse`. It finds Rust, fetches what's missing, and builds the program and all plugins:

```text
./do build
```

The rest of this section is what it does, step by step.

The program that builds Rust code is called `cargo`. A library in Rust is a **crate**, and pparse needs very few from outside: `wasmi`, which runs WebAssembly plugins, and the handful that `wasmi` needs itself. They aren't in the source tree, so a new computer has to fetch them once:

```text
cd packages/pparse/rust
cargo fetch --locked
```

`--locked` means: exactly the versions that are written down in `Cargo.lock`, or stop. If you leave out this step and then run the test script, which never uses the network, you'll meet this message:

```text
error: no matching package named `wasmi` found
location searched: crates.io index
```

It looks as if something had been removed from the internet. All it means is that your computer hasn't got it yet.

## The standard house

From `packages/pparse/rust`:

```text
cargo build --release
```

On a computer with 24 processor threads, this took 35 seconds from nothing. After that, only what has changed is built again. In `target/release` you'll find the command `pparse`, about 3 MB, and a shared library for each plugin.

Every plugin can also be built as WebAssembly. These files run anywhere, inside a sealed box, and the tests want them as well:

```text
cargo build --release --target wasm32v1-none \
    $(ls plugins | sed 's/^/-p pparse-plugin-/')
```

The second line turns the names of the folders into a list of crates. The result is in `target/wasm32v1-none/release`.

That's pparse with the general formats: archives, JSON, pickle, HDF5 and so on. The formats of models are in the folder beside it. This builds both, with the WebAssembly, and puts everything in one place:

```text
cd packages/pparse-models
tools/build.sh
```

**Say `--release`.** Without it, cargo makes a build for debugging in `target/debug`. It's slower, and the Python tests don't look there. They load the libraries in `target/release`, even if those are a week old.

## Telling it where the plugins are

A new `pparse` can do nothing at all:

```console
$ env -u PPARSE_PLUGINS pparse plugins
pparse: no plugin directory: use --plugins DIR or set PPARSE_PLUGINS
```

(`env -u` runs a command without a variable, as on a computer where you haven't set it yet.) The program and its plugins are separate files, and it doesn't guess. Name two folders, the libraries and the schema bundles. In `packages/pparse-models`, after `tools/build.sh`, they are:

```text
export PPARSE_PLUGINS=$PWD/outputs/stage/plugins:$PWD/outputs/stage/bundles
```

If you forget the second one, most things work, which makes it worse. ONNX and TensorFlow Lite don't, because they're schemas and not plugins. When pparse says that it doesn't know a file that it should know, look at this variable first:

```console
$ mkdir nothing
$ PPARSE_PLUGINS=nothing pparse parse model.safetensors
pparse: no plugin identifies model.safetensors; name one with --parser
```

## Choosing the parts

Suppose you want to look into models on a server where you may copy one file and no more. Or you want a pparse that reads two formats and has no code for any other. Then you need the catalog. In `packages/pparse-models`:

```text
./do menuconfig
```

(`do` runs the commands in a file called `Justfile`, like the program `just`, and needs only Python.) In `packages/pparse`, the same command offers only the parts of pparse itself. The first time, this fetches a small Python package for the menu. Then you see something like this:

```text
(Top) → Plugins and bundles → Parsers
...
<M> bson               BSON 1.1
...
<M> darknet            two files of a Darknet model
...
<M> dot                graphs of Graphviz (DOT)
...
{M} elf                ELF
...
[Space/Enter] Toggle/enter  [ESC] Leave menu           [S] Save
[O] Load                    [?] Symbol info            [/] Jump to symbol
```

If you've ever built a Linux kernel, you know this screen. Each part is in one of three states:

| Mark | Meaning |
| --- | --- |
| `<*>` | inside the program |
| `<M>` | a file beside it |
| `< >` | left out |

The space bar changes a line, `?` explains it, and `Q` leaves. Curly brackets, as in `{M}`, mean that some other part needs this one, so you can't leave it out.

Your choices go into a file, `.config`. It has only what differs from the standard, so it stays short, and you can write one by hand:

```console
$ printf 'CONFIG_%s\n' DEFAULT_NONE=y PLUGIN_SAFETENSORS=y PLUGIN_PYTORCH=m > my.config
$ cat my.config
CONFIG_DEFAULT_NONE=y
CONFIG_PLUGIN_SAFETENSORS=y
CONFIG_PLUGIN_PYTORCH=m
```

In words: nothing, except safetensors inside the program and PyTorch beside it. `show` tells you what would be built, without building it:

```console
$ python3 $PPNXT/buildconfig/buildconfig.py show --with $PPNXT/../pparse-models --config my.config --out .
  features                        wasm-wasmi plugin-signatures hunt catalog static-plugins
  profile                         opt-level z, strip true
  plugins inside, native       2  json safetensors
  plugins beside, native       7  bzip2 deflate lzma pickle pytorch zip zstd
  catalogs inside              1  models.pparse-catalog
```

You asked for two plugins and get nine. A PyTorch file is a ZIP archive with a pickle in it, so `zip` and `pickle` have to come along, and with `zip` come the ways a ZIP can be packed. Nobody keeps a list of this. It's read from the source, where a parser names the one it hands data to.

You can insist. There's an option for people who know that their files never use some of it:

```console
$ echo '# CONFIG_PLUGIN_DEPS is not set' >> my.config
$ python3 $PPNXT/buildconfig/buildconfig.py show --with $PPNXT/../pparse-models --config my.config --out .
  features                        wasm-wasmi plugin-signatures hunt catalog static-plugins
  profile                         opt-level z, strip true
  plugins inside, native       1  safetensors
  plugins beside, native       1  pytorch
  catalogs inside              1  models.pparse-catalog
  note: pytorch can hand data to pickle, zip, which this build does not have
  note: safetensors can hand data to json, which this build does not have
```

Then you get what you asked for, and a note about what it can't do. (The line begins with `#`, and still counts. The format comes from the kernel, and so does this oddity.)

## Five houses that are ready to order

Once there's a `.config`, `./do configured` builds what's in it. You don't have to start from an empty form: `./do defconfig NAME` fills it in.

| Name | What you get | Size of `pparse` |
| --- | --- | --- |
| `default` | every plugin as a file of its own | 3.1 MiB |
| `small` | one file that reads safetensors and GGUF | 2.8 MiB |
| `standalone` | one file with everything, as native code | 32 MiB |
| `sandboxed` | one file with everything, as WebAssembly | 14 MiB |
| `full` | `pparse-full`: one file with everything, as native code, that needs nothing from the system | 18 MiB |

*Why is the small one nearly as large as the first?* Because in the first, the plugins aren't counted. Each native plugin brings its own copy of the parts of Rust that it uses, a few hundred kilobytes. That's the price for being able to load any of them alone. As WebAssembly they need far less, and 81 of them fit into 11 MiB.

For the server where you may copy one file, take `standalone`, or `sandboxed` if you'd rather not trust the parsers with the server. Linking native plugins into the program works on Linux only so far. WebAssembly works everywhere.

**The last one is for places where there's nothing.** An ordinary program expects some libraries on the computer, above all libc, with which programs in C talk to the system. A `standalone` pparse expects them too, and on a server with an older Linux it may refuse to start. `pparse-full` brings its own. It's made of two packages, so it's built in the top folder of the workspace:

```text
$ ./do build pparse-full
$ ldd outputs/pparse-full/out/pparse-full
	statically linked
```

It runs in a container that holds no other file. It also has everything in it that `standalone` has, in half the space, because its plugins do without the standard library of Rust: they share what the host has. This works on Linux with an x86-64 processor only so far.

*Can it still load a plugin from a file?* Yes. WebAssembly and plugins in their own process work as always. A native library has to be one that doesn't need libc either, which is an option in the menu: "Native plugins without libc". Any other library is refused with the name of what it misses, unless the system has the same libc that `pparse-full` was built with.

The result of the others is in `outputs/configured/out`, or in `outputs/pparse-full/out` at the top for `pparse-full`. That's not `target/release`, and it's on purpose. The tests load what's in `target/release`, and they'd be quite confused by a pparse that knows two formats.

## A part that you can leave out

Most options take something away. `Hunt for formats in unknown bytes` is a command that all of the five have except `small`. In a file of your own, one line leaves it out:

```console
$ echo '# CONFIG_HUNT is not set' > plain.config
$ python3 $PPNXT/buildconfig/buildconfig.py show --with $PPNXT/../pparse-models --config plain.config --out . | head -1
  features                        wasm-wasmi plugin-signatures
```

*What would you miss?* `pparse parse` asks what a file is. `pparse hunt` asks what begins where in it. Here is a file with 5,000 bytes of `ff`, a tiny safetensors model of 130 bytes, 3,000 bytes of `ff` again, and the first 81 bytes of a ZIP archive that has 121:

```console
$ pparse hunt firmware.bin --as list
# offset, length, format, confidence, end, evidence, in
5000	130	safetensors	likely	claimed	header,offsets
8130	49	zip	likely	claimed	header,next
0	15	markdown	named	open	extension	8130/a.md
# 0 sure, 2 likely, 0 weak; 2 places looked at, 0 bytes skipped
# 1 named by a catalog and not opened
```

Both are where they should be. Of the archive there is one member that is whole, 49 bytes, and the evidence says how that is known: a header, and the next one where the header said that it would be.

*The model is complete. Why is it only likely?* Because nothing in a safetensors file marks its end. Its header says how long it is, and a header can be wrong. pparse calls such an end `claimed`, and believes it if something else begins right there, or the file ends there. Here `ff` follows. A whole ZIP archive ends with a record that points back to its start, so it would be `sure`.

What did the hunt look at? `--raw` shows the places themselves, before anybody has judged them:

```console
$ pparse hunt firmware.bin --raw
# raw hits, not judged: offset, format, tag, checks
5008	safetensors	header	++
8130	zip	local	+
# 2 hits in 8211 bytes
```

The first is 5,008 and not 5,000, since the mark of safetensors is its ninth byte: the `{"` after the length. The two `+` are checks that this place passed: the length before the mark makes sense, and that many bytes are there. In ordinary files most such places are nothing, some 20,000 of them in each gigabyte. That's why the plugin of the format is asked about each one.

Most formats that have a mark can answer. [The chapter on hunting](pparse-hunting.md) says how. A pparse without the option knows the command, and says that it was built without it. The rest of the code isn't there, and neither are the names of some 2,500 formats that it knows without reading them. Together that's 0.8 MB of `pparse`, and one more plugin.

## Is it the same program?

A build with other options is another program, and you're entitled to some suspicion. The remedy is in [the chapter on testing](pparse-testing.md): send the same file through both, and compare.

```text
A=outputs/stage/target/release/pparse
B=outputs/configured/out/pparse
$A parse model.safetensors | sha256sum
env -u PPARSE_PLUGINS $B parse model.safetensors | sha256sum
```

When the menu was made, three of the first four houses were compared in this way on 420 sample files. There was no difference. (The small one can't read most of them.) For `pparse-full` there's a test that does it with every sample.

> **Rule.** What a program can do may depend on how it was built. What it answers may not.

## When it goes wrong

| You see | It means |
| --- | --- |
| no matching package named `wasmi` | the crates were never fetched: `cargo fetch --locked` |
| no plugin directory | `PPARSE_PLUGINS` isn't set |
| no plugin identifies FILE | a folder is missing in `PPARSE_PLUGINS`, or the plugin isn't in your build |
| no such option: CONFIG_... | a typing mistake in `.config`, or the plugin is gone |
| a test fails that has nothing to do with your change | an old build in `target/release`: build both kinds again |
| Permission denied in `target` | somebody else built there: set `CARGO_TARGET_DIR` to a folder of your own |

## Adding an option

If you've written something that not everybody wants, make it an option. That takes two steps, both in `packages/pparse/buildconfig`:

1. In `Kconfig`, describe it: a name, a line for the menu, a standard value, and a help text for the person who has never heard of it.
2. In `buildconfig.py`, the function `plan` turns choices into what cargo understands. Add yours there.

For a new plugin there's nothing to do. It's in the menu because its folder is there.

## Summary

`cargo fetch --locked` once, then `cargo build --release`, and `PPARSE_PLUGINS` has to name the folder with the libraries and the one with the bundles. For anything else than the standard, `./do menuconfig` has a line for each part, inside the program, beside it or left out, and it knows which parts need which. Whatever you leave out, what remains has to give the same answers.

Now that it runs, we can look at what it's doing.

## Try it

1. Make a `.config` that reads only Keras files. Which plugins come along, and why does HDF5 bring some of its own? *(Use `show`. The chunks of an HDF5 file can be compressed.)*
2. Build `small` and `standalone`. How long does a second build take if nothing has changed?
3. Someone reports that their pparse can't open an ONNX file, and yours can. What are the first two questions? *(What does `pparse plugins` say on their computer, and what's in their `PPARSE_PLUGINS`?)*
