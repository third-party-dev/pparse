# Identification (host scanner)

How a host decides which parser or profile opens a source. The inputs are the `identification`
objects of manifests, profiles and schema bundles ([manifest.cddl](cddl/manifest.cddl)), and what
plugins say about the content (the probe step); the reference implementation is
`rust/pparse-core/src/scanner.rs` and `probe.rs`.

**Entries.** Each plugin is an entry named by its id; each profile (manifest or bundle) is an entry
named by the profile name, parsed by its plugin with the profile's fixed state.

**A hit.** An entry matches a source when

- the source's base name ends with one of its `extensions` (ignoring case), or
- one of its `magic` signatures `[offset, bytes]` equals the source's bytes at that offset. The
  signatures are alternatives: any one is enough. A signature beyond the sampled bytes cannot match;
  hosts sample at least the largest `offset + length`.

`tags`, `judge` and `mime` are for a hunt and for other programs ([hunting.md](hunting.md)), and change nothing here. An entry's `aliases` find it like its name.

**Confidence.** A name hit is `extension`, a signature hit is `magic`, and a plugin whose `rank` is
`structure` can raise a hit to `structure` when its probe step confirms the content, or drop the hit
when the probe refuses it. No answer keeps the hit at its lower confidence. An entry's
`rank` caps what its hits count for: rank `extension` never gives more than `extension`.

**The probe step.** Rank `structure` declares that a plugin has a probe. The host probes only entries
that already have a hit, before it opens anything. A probe is an ordinary step on a context that is
thrown away afterwards, so it works the same for every kind of plugin:

- The first `Input` has the state `["probe", name]`, where `name` is the source's base name; the
  entry's fixed state, in full; the whole source as its span, with its end; and no windows. `live` and
  `save` are false. The node reference stands for nothing.
- The plugin answers `done` with the verdict as its state: `true` (the content is in this format),
  `false` (it is not) or `null` (what was read does not say, for example because the file may be cut).
- Or it answers `wait` with `bytes` requests, for ranges inside the source. The next `Input` has the
  state the plugin returned and the windows for exactly those requests, fewer bytes than asked only if
  the source could not be read.
- A probe takes at most 8 steps and asks for at most 256 KiB in all of them. These are constants of the
  contract, so the answer is the same on every host.
- Anything else is no answer, the same as `null`: ops, live output, another request, `again`, `failed`, a
  trap, a request outside the source or over the limit, an unavailable plugin.

A probe should say `false` only when the content cannot be the format. A format built on a container
(PyTorch on zip) has the container's signature as its `magic`, lists the container in `supersedes`, and
answers `false` for an archive that is not its own; the container's entry then wins alone. Probes are not
part of a recording (`--record`).

**Winners.** The host keeps the entries at the highest confidence, then removes those named in the
`supersedes` of another remaining entry. Several winners are possible; each opens as its own
result.

**Opening.** The winner's fixed state is its profile's inline `fixed` value, or the bytes of its
bundle file, or none. Its `load-policy` says how far to load: `identify` and `lazy` register the root
and load nothing now, `depth n` loads children down to depth `n` (required children load anyway),
`full` loads everything.

## Inside containers

A parser of a pure container (zip, tar, gzip) does not know what its entries are, and does not guess: it sends
`identify(id, name, range)` and the host applies the rules above to the range as if it were a file. The base name
is what follows the last `/` of `name`. The range can be in a derived source; a probe then reads decoded bytes.

The reply lists the winners as `[parser, profile]`, `profile` being null when the plugin itself won. With exactly
one, the container adds a `thunk` for that parser under the entry, with fixed state `["empty"]` or
`["profile", profile]`. With none, or with several, the entry stays as it is: which one to open is the user's
choice. How far the entry is loaded is the host's policy, not the winner's `load-policy`.

A format built on a container (PyTorch on zip) decides for itself what the entries are. It opens the container
with `{identify: false, parsers: [[name, parser, fixed, kind], ...]}` as fixed state. `kind` can be left out: it is
`array` or `object` for a tree that the format itself pages through.

A host without an identification table answers with an empty list.
