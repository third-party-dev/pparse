# Building pparse

This chapter takes you from the source of pparse to a program that reads a file. The usual build is one command. After that, you can choose what goes in: a program of one file for a server, or one that knows two formats and has no code for any other.

> **The question.** How do you build pparse, and how do you get one with only the parts that you want?

## What you need

| For | You need |
| --- | --- |
| the program and its plugins | Rust, installed with `rustup`, and a C compiler, which Rust links with |
| `./do`, the Python host and the tests | Python 3.9 or later |

In the workspace yannt-ws, Rust is there already: its folder `cache/` has one after the first `./do build` at the top. You don't have to choose a version. `rust/rust-toolchain.toml` names it, and `rustup` gets what's missing.

A few jobs need more, and most people never do them: `xmllint` for checks of the XML form, `flatc` and `protoc` to make the schema bundles again, a nightly Rust and `cargo-fuzz` for fuzzing.

## Build it, and read a file

```text
$ cd packages/pparse
$ ./do build
```

`./do` runs the commands of the file `Justfile`, like the program `just`, and `./do` alone lists them. The first build took 37 seconds with twelve processor threads. After that, only what has changed is built again.

| In `rust/target` | |
| --- | --- |
| `release/pparse` | the program, about 3 MB |
| `release/libpparse_plugin_*.so` | the plugins, each a file of its own |
| `wasm32v1-none/release/*.wasm` | the same plugins as WebAssembly, which run on any computer inside a sealed box |

The program and its plugins are separate files. If nobody says where the plugins are, the program looks beside itself, where the build has just put them. The variable `PPARSE_PLUGINS` names other folders, and we'll need that in a moment. You can set it now:

```text
$ export PPARSE_PLUGINS=$PWD/rust/target/release
$ echo '{"name": "toy", "sizes": [3, 4]}' > toy.json
$ rust/target/release/pparse parse toy.json
node @1:0+33
  object @1:0+32
    member @1:1+13 = "name"
      string @1:9+5 = "toy"
    member @1:16+15 = "sizes"
      array @1:25+6
        int @1:26+1 = 3
        int @1:29+1 = 4
```

That pparse knows the general formats: archives, JSON, pickle, HDF5 and so on. The formats of models are in a package of their own, pparse-models, which has to be beside this one. There, `./do build` builds both, and puts everything in one place:

```text
$ cd ../pparse-models
$ ./do build
$ export PPARSE_PLUGINS=$PWD/outputs/stage/plugins:$PWD/outputs/stage/bundles
```

The second folder has the **bundles**, schemas from which pparse reads formats such as ONNX and TensorFlow Lite without a plugin.

## Start from a preset

Now for a build of your own. The shortest way is a preset. `./do defconfig` lists them:

```text
$ ./do defconfig
default      What a plain `cargo build --release` gives: every plugin as a file ...
full         pparse-full: one static binary with every plugin, bundle and source ...
sandboxed    One binary with every plugin and bundle in it, as WASM: each plugin ...
small        One binary that reads JSON and ZIP archives, and has no loader for ...
standalone   One binary with every plugin and bundle in it, as native code.
```

(The lines are shortened.) Take the small one, in `packages/pparse`:

```text
$ ./do defconfig small
.config is the preset small. Change it with `just menuconfig`, build it with
`just configured`.
$ ./do build
$ ls outputs/configured/out
plugins  pparse
$ env -u PPARSE_PLUGINS outputs/configured/out/pparse parse toy.json
node @1:0+33
  object @1:0+32
...
```

(`env -u` runs a command without a variable.) This `pparse` is one file of 2.5 MiB. The folder `plugins` beside it is empty, and nobody has to say where the plugins are, because they're inside. You can copy the file to a server and use it there.

The first `defconfig` or `menuconfig` puts a small Python package for the menu into `outputs/`. What you chose is in the file `.config`:

```text
$ cat .config
# Build options of pparse: change them with `just menuconfig`. Only what differs
# from the defaults is here.
# CONFIG_WASM is not set
# CONFIG_PLUGIN_SIGNATURES is not set
# CONFIG_HUNT is not set
CONFIG_DEFAULT_NONE=y
# CONFIG_PLUGIN_DEPS is not set
CONFIG_PLUGIN_JSON=y
CONFIG_PLUGIN_ZIP=y
CONFIG_PLUGIN_DEFLATE=y
```

A line such as `# CONFIG_HUNT is not set` looks like a comment, and still counts. The format comes from the Linux kernel, and so does this oddity.

**While there is a `.config`, `./do build` in this folder follows it.** To get the usual build again, delete the file. A `.config` that was there before `defconfig` isn't lost: it's called `.config.old` now.

A build of your own never touches `rust/target/release`. The tests load what's in there, and they'd be quite confused by a pparse that knows two formats.

### Which one?

In `packages/pparse`, the presets have the general formats, and in `packages/pparse-models` those and the formats of models. The commands are the same, but there the build is `./do configured`, since `./do build` always makes the usual one. The sizes are those of the program, without files beside it:

| Preset | What you get | pparse | pparse-models |
| --- | --- | --- | --- |
| `default` | every plugin as a file of its own | 3.2 MiB | 3.2 MiB |
| `small` | one file with a few formats: JSON and ZIP, or Safetensors and GGUF | 2.5 MiB | 2.8 MiB |
| `standalone` | one file with everything, as native code | 15.8 MiB | 31.7 MiB |
| `sandboxed` | one file with everything, as WebAssembly | 7.6 MiB | 13.7 MiB |
| `full` | one file with everything that needs nothing from the system | | 18.2 MiB |

*Why is `small` nearly as large as `default`?* Because in `default` the plugins aren't counted. Each native plugin brings its own copy of the parts of Rust that it uses, a few hundred kilobytes. That's the price for being able to load any of them alone. As WebAssembly they need far less.

For a server where you may copy one file, take `standalone`, or `sandboxed` if you'd rather not trust the parsers with the server. Native plugins can be linked into the program on Linux only so far. WebAssembly works everywhere.

## Change it in the menu

A preset is a beginning. `./do menuconfig` opens what's in `.config`, or the usual build if there is none:

<figure>

![The program menuconfig in a terminal. Under the title "pparse build options" is the list of parsers from bson to numpy, each with a mark before its name, mostly M in angle brackets. At the bottom are the keys](../../diagrams/pparse-menuconfig.svg)

<figcaption>The menu <b>Plugins and bundles</b>, <b>Parsers</b>, of the usual build. The mark before each name says where the part goes. In curly brackets, as for <code>elf</code>, it's held by another part.</figcaption>
</figure>

If you've ever built a Linux kernel, you know this screen. Each part is in one of three states:

| Mark | In `.config` | Meaning |
| --- | --- | --- |
| `<*>` | `=y` | inside the program |
| `<M>` | `=m` | a file beside it |
| `< >` | `is not set` | left out |

The space bar changes a line, or opens a menu. `?` explains the line, `/` looks for a name, `ESC` goes back, and `Q` leaves and offers to save. Curly brackets, as in `{M}`, mean that another part needs this one, so you can't leave it out.

So to add NumPy files to the small build, these are the steps:

```text
$ ./do defconfig small
$ ./do menuconfig          # Plugins and bundles, Parsers, numpy: space, twice, for <*>
$ ./do build
```

Besides the plugins, the menu has what the host can do, what the compiler optimizes for, and sources of bytes that aren't files, such as the memory of a program.

### pparse-view

The menu has an entry for another program, too. **pparse-view** shows a file as pparse sees it, in a terminal: its tree, its bytes, and the way between them. It uses pparse's code, and pparse has nothing of it, so the entry changes nothing in pparse. It's on in the usual build, and off in `small` and `full`.

The same program works behind an extension for VS Code and an app with a window of its own. These need more tools, node above all, so they're off in the menu. You don't have to open it for them:

```text
$ ./do build-vsix
$ ./do build-app
```

Each builds what it needs, and leaves one file in `dist/`. Its name has the version of pparse, since both are released together. In the workspace, `./do build pparse-vsix` and `./do build pparse-app` make the same with the formats of models inside.

## See it before you build it

The menu writes a file, and you can write it by hand, too. `buildconfig.py`, in the folder `buildconfig`, is what `./do` calls for all this. Its command `show` says what would be built. `--config` names a file other than `.config`, so you can keep several:

```console
$ printf 'CONFIG_%s\n' DEFAULT_NONE=y PLUGIN_JSON=y PLUGIN_ZIP=m > my.config
$ cat my.config
CONFIG_DEFAULT_NONE=y
CONFIG_PLUGIN_JSON=y
CONFIG_PLUGIN_ZIP=m
$ buildconfig.py show --config my.config --out .
  features                        wasm-wasmi plugin-signatures hunt catalog static-plugins
  profile                         opt-level z, strip true
  plugins inside, native       1  json
  plugins beside, native       5  bzip2 deflate lzma zip zstd
  pparse-view                  1  program
```

In words: nothing, except JSON inside the program and ZIP beside it. You asked for two plugins and get six, because with `zip` come the ways in which a ZIP can be packed. Nobody keeps a list of this. It's read from the source, where a parser names the one it hands data to.

You can insist. There's an option for people who know that their files never use some of it:

```console
$ echo '# CONFIG_PLUGIN_DEPS is not set' >> my.config
$ buildconfig.py show --config my.config --out .
  features                        wasm-wasmi plugin-signatures hunt catalog static-plugins
  profile                         opt-level z, strip true
  plugins inside, native       1  json
  plugins beside, native       1  zip
  pparse-view                  1  program
  note: zip can hand data to bzip2, deflate, lzma, zstd, which this build does not have
```

Then you get what you asked for, and a note about what it can't do.

What the host can do is an option as well. Hunting for formats in unknown bytes, for example, is in every preset but `small`, and one line leaves it out:

```console
$ echo '# CONFIG_HUNT is not set' > plain.config
$ buildconfig.py show --config plain.config --out . | head -1
  features                        wasm-wasmi plugin-signatures
```

A pparse without it knows the command `hunt`, and says that it was built without it. What hunting is good for is in [What's in this heap?](../pparse/hunting.md).

## One file that needs nothing

An ordinary program expects some libraries on the computer, above all libc, with which programs in C talk to the system. `standalone` expects them too, and on a server with an older Linux it may refuse to start. The preset `full` brings its own. Its result is called **pparse-full**, and it's made of both packages, so it's built in the top folder of the workspace:

```text
$ ./do build pparse-full
$ ldd outputs/pparse-full/out/pparse-full
	statically linked
```

It runs in a container that holds no other file. It has everything in it that `standalone` has, in less space, because its plugins do without the standard library of Rust and share what the host has. This works on Linux with an x86-64 processor only so far.

*Can it still load a plugin from a file?* Yes. WebAssembly and plugins in their own process work as always. A native library has to be one that doesn't need libc either, which is an option in the menu: "Native plugins without libc". Any other library is refused with the name of what it misses, unless the system has the same libc that `pparse-full` was built with.

## Is it the same program?

A build with other options is another program, and you're entitled to some suspicion. Send the same file through both, and compare:

```text
$ rust/target/release/pparse parse toy.json | sha256sum
$ env -u PPARSE_PLUGINS outputs/configured/out/pparse parse toy.json | sha256sum
```

[The chapter on testing](pparse-testing.md) has more ways to do this. When the menu was made, three of the presets were compared like this on 420 sample files, without a difference. For `pparse-full` there's a test that does it with every sample.

> **Rule.** What a program can do may depend on how it was built. What it answers may not.

## What `./do build` does

You can do the same by hand, with `cargo`, the program that builds Rust. In `packages/pparse/rust`:

```text
$ cargo fetch --locked
$ cargo build --release
$ cargo build --release --target wasm32v1-none \
    $(ls plugins | sed 's/^/-p pparse-plugin-/')
```

The first line gets the libraries from outside, called **crates**: `wasmi`, which runs WebAssembly plugins, and the handful that `wasmi` needs itself. `--locked` means exactly the versions that are written down in `Cargo.lock`. The second line builds the program and the native plugins. The third turns the names of the folders into a list of crates, and builds them as WebAssembly.

**Say `--release`.** Without it, cargo makes a build for debugging in `target/debug`. It's slower, and the Python tests don't look there. They load the libraries in `target/release`, even if those are a week old.

## Adding an option

If you've written something that not everybody wants, make it an option. That takes two steps, both in `packages/pparse/buildconfig`:

1. In `Kconfig`, describe it: a name, a line for the menu, a standard value, and a help text for the person who has never heard of it.
2. In `buildconfig.py`, the function `plan` turns choices into what cargo understands. Add yours there.

For a new plugin there's nothing to do. It's in the menu because its folder is there.

To add a preset, choose it in the menu and copy `.config` to `buildconfig/presets/NAME.config`. Its first line says what it's for, and `./do defconfig` prints that.

## When it goes wrong

A `pparse` that finds no plugins says so. One that finds only some of them is harder to see through, since it blames the file. Take the program away from the plugins that lie beside it, and then name a folder with nothing in it:

```console
$ mkdir alone
$ cp $(command -v pparse) alone/
$ env -u PPARSE_PLUGINS alone/pparse plugins
pparse: no plugin directory: use --plugins DIR or set PPARSE_PLUGINS
$ mkdir nothing
$ PPARSE_PLUGINS=nothing pparse parse model.safetensors
pparse: no plugin identifies model.safetensors; name one with --parser
```

| You see | It means |
| --- | --- |
| Rust isn't here | install it with `rustup`, or run `./do build` once in the top folder of the workspace |
| no matching package named `wasmi` | the crates were never fetched: `cargo fetch --locked`. It has nothing to do with the crate |
| no plugin directory | `PPARSE_PLUGINS` isn't set, and there are no plugins beside the program |
| no plugin identifies FILE | a folder is missing in `PPARSE_PLUGINS`, often that of the bundles, or the plugin isn't in your build |
| the new program isn't in `rust/target/release` | there's a `.config`: look in `outputs/configured/out`, or delete it |
| no such option: CONFIG_... | a typing mistake in `.config`, or the plugin is gone, or it belongs to pparse-models |
| a test fails that has nothing to do with your change | an old build in `target/release`: build again |
| Permission denied in `target` | somebody else built there: set `CARGO_TARGET_DIR` to a folder of your own |

## Summary

`./do build` makes the program and all plugins, and `PPARSE_PLUGINS` says where they are. For a build of your own, start with `./do defconfig NAME`, change it with `./do menuconfig`, and build again: the result is in `outputs/configured/out`. Each part is inside the program, beside it or left out, and the menu knows which parts need which. Whatever you leave out, what remains has to give the same answers.

## Try it

1. Write a config that reads only HDF5 files. Which plugins come along? *(Use `show`. The chunks of an HDF5 file can be compressed: `deflate`, `lz4` and `zstd`.)*
2. Build `small`, and then `standalone`. How long does a second build take if nothing has changed?
3. Someone reports that their pparse can't open an ONNX file, and yours can. What are the first two questions? *(What does `pparse plugins` say on their computer, and what's in their `PPARSE_PLUGINS`?)*
