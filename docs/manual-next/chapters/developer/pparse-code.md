# A map of pparse's code

In San Jose, California, there's a house with about 160 rooms, where one staircase climbs up to a ceiling and stops. A door on an upper floor opens onto a drop to the garden. Sarah Winchester, heir to a rifle fortune, had the house built and rebuilt from the 1880s until she died in 1922. Tour guides
will tell you it was to confuse ghosts. There's no proof of that. An earthquake explains at least some of it: in 1906 it brought down the tower and the upper floors, and they weren't rebuilt.

Every large program has a staircase like that somewhere. The people who built it know why it's there. A visitor needs a floor plan.

> **The question.** Somebody reports that pparse gets one number wrong. Or you'd like to read files from a new kind of place. Which of the hundreds of files do you open first?

## The five wings

```text
packages/pparse/
  spec/        what everyone agreed on: messages and rules
  rust/        the host, the plugins and the codecs in Rust
  python/      the second host, a kit for plugins, most tests
  fixtures/    small sample files, and the scripts that make them
  tools/       test runners, and generators for schema bundles
```

If you take one thing from this chapter, let it be the first line. When the code surprises you, read `spec/` before you change anything. The two hosts and all the plugins were written to match it. If you "fix" one of them against the specification, the others will disagree with you by the next test run.

| To know | Read |
| --- | --- |
| what a step message holds | `spec/step-contract.md`, and `spec/cddl/step.cddl` in the notation of machines |
| what a host has to check, and when | `spec/host-semantics.md`, a numbered list of rules |
| how a file is recognized | `spec/identification.md` |
| how an address is taken apart | `spec/unipath.md` |
| how a parse is saved | `spec/store-dump.md` |
| what a WebAssembly plugin may use | `spec/wasm-profile.md` |

The numbered rules are worth a bookmark. Comments in the code and the names of tests refer to them.

## The host in Rust

```text
rust/
  pparse-host/       the command `pparse`: options, printing, recordings
  pparse-platform/   everything that touches the computer
    lib.rs             files as sources, small caches
    mmap.rs            files mapped into memory
    native.rs          plugins as shared libraries
    wasm.rs            plugins as WebAssembly modules
    rpc.rs             plugins as processes
    discovery.rs       finding them
  pparse-wasm/       the engine that runs WebAssembly; yannt uses it, too
  pparse-core/       everything that thinks
    driver.rs          the loop: run a step, check it, commit it
    driver/derive.rs     decoded data, checkpoints
    driver/deref.rs      looking things up in a finished tree
    driver/resolve.rs    following a unipath
    driver/identify.rs   letting plugins look inside a file
    driver/stopped.rs    stopping when bytes are still to come, and going on
    store.rs           nodes, sources, overlays, errors
    values.rs          each different value, once
    scanner.rs         which plugin fits?
    dump.rs            saving and loading a store
  pparse-msg/        the messages, as types
  pparse-cbor/       the messages, as bytes
  pparse-xml/        a store as XML, and back
```

How large is each of them? Line counts are a crude measure, but they show where the thinking is. In December 2026, in round numbers:

```text
pparse-core       6,100 lines
pparse-platform   2,000
pparse-msg        1,900
pparse-xml        1,700
pparse-cbor       1,000
pparse-host         800
```

The core is the largest part of the host, and the largest file in it is the driver. That's as it should be. If the part that touches the computer were the largest, there would be thinking in the wrong place.

**Where the dangerous code is.** Rust checks a great deal about memory by itself. Code that has to go around these checks must say so with the word `unsafe`. The core forbids the word altogether, in its first lines. In the host, there are just two files where it's unavoidable. In one, the operating system lends out memory. In the other, a
foreign library is called:

```console
$ cd "$PPNXT/rust" && grep -l 'unsafe {' $(find pparse-host pparse-platform pparse-core pparse-msg pparse-cbor -name '*.rs')
pparse-platform/src/mmap.rs
pparse-platform/src/native.rs
```

If pparse ever crashes in a way that Rust is supposed to make impossible, the search starts in those files, or in a native plugin.

## The plugins

```text
rust/
  pparse-sdk/        what every plugin needs: memory, sessions, exports
    reads.rs           "write it as if the file were in memory"
    live.rs            notes that stay between steps
    codec.rs           the frame for a codec: windows, checkpoints
    dtype.rs           names of number types
  plugins/           one crate for each parser and codec plugin
    safetensors/  json/  gguf/  zip/  pickle/  pytorch/  hdf5/ ...
  codecs/            the decoders themselves, as plain libraries
    deflate/  zstd/  lzma/  bzip2/  ppmd/  rar/ ...
```

Why do codecs appear twice? The library in `codecs/deflate` turns packed bytes into unpacked ones and has never heard of pparse. The plugin in `plugins/deflate` wraps it in messages. So the decoder can be tested and fuzzed by itself, and a parser that needs a few packed bytes in the middle of a step can use the library without a detour through the host.

Most plugins have the same few files. `lib.rs` has the manifest at the top, then the steps. If there's a `state.rs`, it describes the notes that the parser keeps. The name of any other file says which corner of the format it handles, like `lexer.rs` in `json`.

**Formats without code.** You'll look in vain for a folder called `onnx` or `tflite`. Those formats are Protocol Buffers and FlatBuffers with a schema. The plugins `protobuf` and `flatbuffers` read any of them, given the schema. The schemas are in `bundles/`, and the list is in `tools/bundles/make_bundles.py`. Adding such a format takes a few lines there and no parser.

## The host in Python

The folder `python/thirdparty/pparse/` has the same floor plan, with nearly the same names. If you've found something in one of them, you know where it is in the other:

| In Rust | In Python |
| --- | --- |
| `pparse-core/src/driver.rs` | `driver.py` |
| `pparse-core/src/driver/derive.rs` | `derive.py` |
| `pparse-core/src/store.rs` | `store.py` |
| `pparse-core/src/scanner.rs` | `scanner.py` |
| `pparse-platform/src/lib.rs` | `sources.py` |
| `native.rs`, `wasm.rs`, `rpc.rs` | `loaders.py` |
| `pparse-sdk` | `sdk.py` |

If you want to *understand* the machinery, read the Python side first. It says the same in fewer words, and you can stop it with a debugger or put a `print` into it. If you want to *change* it, you have to change both, and then the specification, which really comes first.

## Where to go with what

| You want to | Open |
| --- | --- |
| fix a wrong value in a format | `rust/plugins/NAME/src/lib.rs`, and a sample in `fixtures/` that shows it |
| add a format that has a schema | `tools/bundles/make_bundles.py` |
| add any other format | a copy of `rust/plugins/example`, 49 lines |
| know why a file is recognized as the wrong thing | the manifests, then `scanner.rs` |
| make reading faster | `pparse-platform/src/lib.rs` |
| try another WebAssembly engine | the traits in `pparse-wasm/src/lib.rs` |
| read from a new kind of place | the trait `Sources` in `driver.rs`, implemented in the platform |
| change what the command prints | `pparse-host/src/lib.rs` |
| find out why a step was refused | the function `plan` in `driver.rs`: the text of the error is there |

The last one is a habit worth having. Error messages in pparse are short and fixed, so searching the source for the text takes you straight to the check that failed.

> **Rule.** The order of trust is: specification, tests, code, comments. When two of them disagree, somebody has made a mistake, and it's rarely the one at the front.

## Staircases to the ceiling

No plan is complete without the odd corners. A few that a visitor would trip over:

- The formats of models aren't here. They're in `packages/pparse-models`, which has the same folders for its own plugins, bundles and tests. Nothing in `packages/pparse` may need them, and a test sees to that.
- There's an older generation of pparse in `legacy/`, with the same name in Python. Never install both in one environment.
- `store.rs` knows a kind of source called `Http`. Nothing makes one. It's a door that was put in for a room that hasn't been built.
- The plugin called `conformance` parses no format. It exists to misbehave in controlled ways, and it exists twice, in Rust and in Python. Both have to answer every test message with the same bytes.
- `tests` is a word with two meanings. Tests of one crate sit next to the crate's code. Tests of everything together are in `python/tests/`, because it's easier to drive two hosts from there.

## Summary

Start with `spec/`. In the host, `pparse-core` thinks, `pparse-platform` touches the computer, and `pparse-host` talks to you. Plugins have a folder each and share the SDK. The Python host has the same rooms under nearly the same names, and it's the better one to read.

Knowing the rooms isn't knowing what happens in them. But you can't watch anything happen in a house that hasn't been put up, so the next chapter builds it. After that, we go to the busy rooms, starting with the busiest.

## Try it

1. A tensor in a GGUF file shows a wrong shape. Name the two files you'd look at first. *(`rust/plugins/gguf/src/lib.rs`, and `docs` or `spec` of the format to see who is right.)*
2. The message "wait with no outstanding request" appears. Find the line it comes from, in both hosts. Which numbered rule is it about?
3. Someone wants to add a clock to the core, to print how long each step took. Where would the compiler stop them, and where could it go instead?
