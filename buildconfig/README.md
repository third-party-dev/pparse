# Build options

A menu for what goes into a build of pparse, like `make menuconfig` of the Linux kernel.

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

## Presets

`just defconfig` lists them and `just defconfig NAME` starts from one. The `.config` that was there becomes `.config.old`.

| preset | what it is | size of `pparse` |
|---|---|---|
| `default` | every plugin as a file | 2.2 MiB, and the plugins |
| `small` | JSON and ZIP only; in pparse-models, safetensors and GGUF only | |
| `standalone` | everything inside, native code | |
| `sandboxed` | everything inside, as WASM | |

To add one, choose it in the menu and copy `.config` to `presets/NAME.config`, with a first line that says what it is for.

With the plugins and bundles of pparse-models, 2.6 MiB for `small`, 29.7 for `standalone` and 12.0 for `sandboxed`.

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

`.config` has only what differs from the defaults, so plugins that are new follow "Plugins that are not chosen one by one".

`python3 buildconfig/test_buildconfig.py` tests all but the building. kconfiglib is installed into `outputs/kconfig-venv` on first use.
