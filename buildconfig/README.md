# Build options

A menu for what goes into a build of pparse, like `make menuconfig` of the Linux kernel.

`just X` is `../../do X` where `just` is not installed (`do` is in yannt-ws).

```sh
just menuconfig            # choose, in the terminal
just guiconfig             # the same in a window (needs python3-tk)
just build          # build it: outputs/configured/out/pparse, and out/plugins if some are files of their own
```

In the menu, `Space` changes an option, `?` explains it, `/` searches and `Q` leaves and saves. Each plugin and bundle is one of:

| | |
|---|---|
| `<*>` | inside the binary, which then needs no `--plugins` |
| `<M>` | a file beside it |
| `< >` | left out |

A plugin shown as `{M}` or `-*-` is there because another one hands data to it, such as `zip` for `pytorch`.

Without a `.config`, `just build` is `cargo build --release` of the workspace, as before. To go back to that, delete `.config`.
A configured build has a target folder of its own, so it does not replace the libraries in `rust/target/release` that the tests load.

The menu "Sources: bytes that are not files" has what `pparse get` and `pparse hunt` can read besides files, such as `dump:`, the memory in a core file, and `process:`, that of a running program on Linux (`spec/source.md`). Inside the
binary, or as a program `pparse-source-SCHEME` beside the plugins; none is in a default build.

## Presets

`just defconfig` lists them and `just defconfig NAME` starts from one. The `.config` that was there becomes `.config.old`.

| preset | what it is | size of `pparse` |
|---|---|---|
| `default` | every plugin as a file | 2.2 MiB, and the plugins |
| `small` | JSON and ZIP only; in pparse-models, safetensors and GGUF only | |
| `standalone` | everything inside, native code | |
| `sandboxed` | everything inside, as WASM | |
| `full` | `pparse-full`: everything inside, native code, and it needs nothing from the system (Linux on x86-64) | |

To add one, choose it in the menu and copy `.config` to `presets/NAME.config`, with a first line that says what it is for.

With the plugins and bundles of pparse-models, 2.6 MiB for `small`, 29.7 for `standalone`, 12.0 for `sandboxed` and 15.8 for `full`.

`show` and `build` take the name of a preset, too, and then leave `.config` alone: `./buildconfig.py build full --out /tmp/full`.

## pparse-full

One command in `packages/pparse-models`, `just full`, builds it with the plugins and bundles of both packages into
`outputs/full/out/pparse-full`. It is one static file: `ldd` says `statically linked`, and it runs in an empty root folder.

- **Plugins in files** can still be added with `--plugins`, and go before the one inside with the same id. WASM modules and RPC plugins work
  as in any build. Shared libraries work if they need no libc (below). Others need the glibc that `pparse-full` was built with on the
  system; where it is not, `pparse-full plugins -v` says which library is missing, and the plugin inside is used.
- **Native plugins without libc** (`CONFIG_BARE_PLUGINS`): the plugins in Rust are built without the standard library, with an allocator and
  a few functions of their own (`rust/pparse-sdk/src/bare.rs`). `tools/bare.sh` builds all of them like that and checks that none needs
  another library. A plugin that uses `std` cannot be built this way. A panic ends the host, as with other native plugins.
- It is built for speed (`opt-level` 2). For size, 12.3 MiB, take `CONFIG_OPTIMIZE_SIZE=y`; a parse then takes about a third longer.

The same commands in `packages/pparse-models` offer its plugins and bundles as well (`buildconfig.py --with DIR`).

`buildconfig.py show` prints what a build would do. `--config FILE` and `--out DIR` keep several builds apart:

```sh
./buildconfig.py --config presets/small.config --out /tmp/small build
```

## Adding an option

1. Describe it in `Kconfig`: `bool`, `int`, `string`, or a `choice` of several, with a `help` text and what it `depends on`.
2. In `plan()` of `buildconfig.py`, turn it into a cargo feature, a variable of the environment or a setting of the profile.
3. If the build needs a new step for it, that goes into `build()`.

A new plugin or bundle needs nothing: its entry is made from `rust/plugins` and `bundles` of each package. What a plugin hands data to is read from its
source, where it names the other plugin (`parser: "zip"`). An id that is also an ordinary word, as `bytes` is, goes into `WORDS`.

A new source needs nothing either: a crate in `rust/sources`, whose `Cargo.toml` says in `[package.metadata.pparse-source]` which schemes it has and on which platforms it can
be built. To put it inside, `pparse-host` also needs a feature `source-NAME` and a line in `INSIDE` (`rust/pparse-host/src/source.rs`).

`.config` has only what differs from the defaults, so plugins that are new follow "Plugins that are not chosen one by one".

`python3 buildconfig/test_buildconfig.py` tests all but the building. kconfiglib is installed into `outputs/kconfig-venv` on first use.
