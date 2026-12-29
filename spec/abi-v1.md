# Plugin ABI v1

The C declarations are in [pparse_plugin_v1.h](../c/include/pparse_plugin_v1.h).
Messages are those of [step-contract.md](step-contract.md) and
`cddl/manifest.cddl`.

## Plugin ids and the entry symbol

A plugin id matches `[a-z][a-z0-9_]{0,62}` (lowercase ASCII letters,
digits and underscores, at most 63 characters). That is a valid C
identifier, so the native entry symbol is `pparse_plugin_v1_<id>`, for
example `pparse_plugin_v1_safetensors_index`. Profile names and unipath
driver names may use other characters; only the plugin id forms a symbol.

## Native shared libraries

The library exports exactly one global symbol, `pparse_plugin_v1_<id>`, a C
calling convention function with no arguments that returns a pointer to an
immutable `struct pparse_plugin_v1`. The host:

1. checks the binary header matches its CPU before loading;
2. calls the entry and checks `abi_version == 1`, refusing anything else;
3. calls `manifest` on a fresh context and checks that the manifest's `id`
   matches the symbol and its `abi-version` is 1.

**Who allocates, who frees.**

| Object | Allocated by | Freed by | Valid until |
|---|---|---|---|
| context (arena) | plugin, in `new_context` | plugin, in `free_context`, called by the host | `free_context`; the host frees every context it created, also after failures |
| input buffer | plugin, in `alloc` | never individually; reset by the next `alloc` | the next `alloc` or `free_context` |
| output buffer (step result, manifest) | plugin, inside its arena | never individually | the next `alloc` or `free_context`; the host copies what it keeps |
| fixed state | plugin, below the watermark, on the first step | with the context | `free_context` |

A context handle or offset of zero means failure. Offsets are 32-bit
offsets into the context's arena; offset zero is never a valid allocation.
`arena_base(context)` returns the arena's current native address. The arena
may move during `alloc` or `step`, so the host reads `arena_base` again
after every such call before turning an offset into an address. This entry
is the one addition to plan section 8.2: it lets native and WASM plugins use
the same 32-bit `offset << 32 | length` packing on 64-bit hosts.

**A step.** The host calls `alloc(context, length)`, which resets the arena
above the fixed-state watermark and returns an offset with room for
`length` bytes. The host writes the CBOR `Input` there and calls
`step(context, offset, length)`, which returns `offset << 32 | length` of
the CBOR `Output`, or 0 on failure. `manifest(context)` returns the same
packing for the CBOR manifest. Message lengths are capped by the host (well
below 4 GiB); they describe a message, never a file.

**Fixed state on native and WASM contexts.** The first step on a fresh
context carries `["full", digest, value]`. The plugin copies what it needs
of the fixed state into the low part of its arena, sets the watermark above
it, and checks the digest on every later step (`["digest", digest]`),
failing a step that does not match. Fixed state never changes during a
context's lifetime. Contexts are reused only for the same plugin and digest.

**Parallelism.** Parallel steps use separate contexts. A context is never
used by two threads at once.

**Failure.** A null return, an invalid output or a plugin abort commits
nothing. The host frees or abandons the context and retries on a fresh one,
or marks the node failed. Native plugins run in the host's process without a
sandbox: a crash ends the host. Untrusted plugins run as WASM or RPC.

## WASM modules

A WASM module exports `memory` and the functions `pparse_abi_version`,
`pparse_new`, `pparse_free`, `pparse_alloc`, `pparse_step` and
`pparse_manifest`, with the signatures of the C table (context and offsets
are `i32`, packed results `i64`). There is no `arena_base`: offsets index
the exported linear memory. The module **imports nothing**; the host rejects
a module with any import before instantiation, and checks the feature
profile of [wasm-profile.md](wasm-profile.md). Ownership and lifetimes are
as in the table above. A trap invalidates the instance; nothing is
committed, and the host replaces the instance before retrying. Fixed state
is delivered as for native contexts.

## RPC plugins

An RPC plugin is a process speaking frames over stdio (or a socket): a
four-byte unsigned big-endian length followed by exactly one CBOR message.
The receiver checks the length against its frame cap before allocating.
The session is **strictly sequential**: the host sends one request frame
and waits for its reply before sending the next.

| Host sends | Plugin replies |
|---|---|
| `["manifest"]` (first frame of a session) | `["manifest", manifest]` |
| `["fixed", digest, value]` (once per fixed state per session, before the first step using it) | `["fixed", digest]` |
| `["step", input]` | `["step", output]` |
| `["shutdown"]` | none; the plugin exits |

The `input` of an RPC step always carries `["digest", digest]`, naming a
fixed state already sent in this session. Either side may answer a frame
with `["error", code, message]` (a transport or protocol failure, codes from
`error-code`); the host then ends the session. A process that exits or
breaks the framing commits no pending step output.

## Static objects (later)

Static objects follow the same table and the same single global symbol, and
have no load-time constructors or global state. After a partial link
(`ld -r`, then `objcopy --keep-global-symbol=pparse_plugin_v1_<id>`) nothing
else is global. Each object places a pointer to its entry function in a
named section that the host walks without generated code:

- ELF: section `pparse_plugins`, bounded by `__start_pparse_plugins` and
  `__stop_pparse_plugins`;
- Mach-O: `__DATA,__pparse_plugins`, bounded by
  `section$start$__DATA$__pparse_plugins` and
  `section$end$__DATA$__pparse_plugins`;
- PE: grouped sections `.pparse$a` (start marker), `.pparse$m` (entries),
  `.pparse$z` (end marker).

## Discovery files (directory source)

A host that discovers plugins from a directory looks for these files, searching subdirectories:

- `*.so`: a native plugin. Its id is the suffix of its `pparse_plugin_v1_<id>` symbol.
- `*.wasm`: a WASM plugin. Its id is the one in its manifest.
- `*.pparse-rpc`: an RPC plugin descriptor, a UTF-8 text file: `exec <program>` (once; a relative
  path containing `/` is relative to the descriptor, a bare name is looked up on `PATH`),
  `arg <text>` (one argument per line, in order, rest of the line verbatim) and `env KEY=VALUE`;
  blank lines and lines starting with `#` are ignored.
- `*.pparse-bundle`: a CBOR `schema-bundle` ([manifest.cddl](cddl/manifest.cddl)). Its `files` are
  paths relative to the bundle file, may not leave its directory, and must match their SHA-256.
  `plugin` and `plugin-version` must equal an id and version found by the same scan.

The manifest always comes from the plugin. It is cached under the SHA-256 of the file (of the
descriptor plus the program file for RPC plugins, and of the file plus the id for a native
library). A native library is never unloaded, so a second file at the same path in one process is
refused; replace libraries by renaming a new file over the old one and restart the host.

### Plugins that lie with the program

If no directory, server or plugin inside the program says otherwise, the host in Rust searches the directories `plugins` and `bundles`
beside the program, as above, and takes the native plugins in the program's own directory: files with the names that cargo gives them
(`libpparse_plugin_ID.so`), without what is below, and without `conformance` and `example`. So a build runs from where it was built,
and an archive from where it was unpacked.

### Installed packages

Python packages name their plugins with entry points, in the group `pparse.plugins`. The host in Python reads those of every installed package:

    [pparse.plugins]
    rust = thirdparty.pparse.plugins.rust
    python.mug = mugs.parser:Mug

- The **name** begins with the language in which the plugins were written, in small letters. If a package needs more than one entry
  for a language, a point and a name follow. A wheel says the language in its metadata, too: `Programming Language :: Rust`.
  `schema` stands for bundles and catalogs, which are data.
- A **value** without `:` is a package without code. Its folder is searched like a directory, for all of the files above and for catalogs.
- One with `:` names a class or function in Python that makes a plugin (`sdk.Plugin`). It runs in the process of the host. The module is imported
  by every command that needs plugins, so it should be quick to import.

Installed plugins come after all others, and compiled ones before those in Python: with the same id, the first is taken. If signatures are asked
for, compiled plugins need theirs, and a plugin in Python is refused, since it has none.

## Revisions of v1 before release

ABI v1 has not been released. Until the first release, message changes amend v1 in place and are listed
here; `abi_version` and the entry symbol stay `1` and `pparse_plugin_v1_<id>`. After the first release, any
change to an existing message encoding raises `abi_version`, and plugins and hosts negotiate by refusing a
version they do not know (as rule 2 of the native load above).

| Date | Change | Messages | Compatible with earlier v1? |
|---|---|---|---|
| 2026-12-18 | `deref` request and reply; `kind` on `child` requests and `thunk` ops; `consumed` on the `child` reply; background load order (host policy, no message) | `cddl/step.cddl` | No: `child`, `thunk` and the `child` reply gained a field. Plugins, both hosts, the conformance plugins and `spec/vectors/messages.json` change together. |
| 2026-12-22 | Live state (`live` and `save` in `Input`, `live` in `Output`); `at`, `open` and `close` ops; `wait` may carry ops and a new state | `cddl/step.cddl` | No: `Input` and `Output` gained fields. Plugins, both hosts, the C example and `spec/vectors/messages.json` change together. |
| 2026-12-27 | A `save` input with a budget of 0 `bytes` only frees the state: the answer may be null ([step-contract.md](step-contract.md)) | None | Yes: a plugin that does not know it answers with the state, which the host ignores. |
| 2026-12-29 | Mapped sources: a `derive` whose params have the entry `map`, the map step (an initial state, no new message), and the role `map` ([step-contract.md](step-contract.md), "Maps") | `cddl/manifest.cddl` | Yes: no plugin had such params. A host from before takes the source for a codec's, whose plugin then fails. |
| 2026-12-23 | The `array` and `object` results of `deref` carry the container node's value; the probe step (an init state, no new message); the `deref` operation `content` | `cddl/step.cddl` | No: the two results gained a field. Plugins, both hosts, the conformance plugins and `spec/vectors/messages.json` change together. |
