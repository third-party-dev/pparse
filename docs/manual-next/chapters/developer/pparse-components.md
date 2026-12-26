# One request through pparse

<!-- files from: ../pparse/nesting -->

On October 7, 1897, a canister shot through an iron pipe under the streets of New York and came out at another post office. It held a Bible, wrapped in an American flag. The answer was back within three minutes, after a round trip of 7,500 feet. On that first day of the city's pneumatic mail, the
officials sent more or less anything that would fit, including, by several accounts, a live cat. It survived.

When the fun was over, the system carried up to 95,000 letters a day, and it ran until 1953. A letter dropped in at one post office was sorted, packed, launched, caught, relaunched and sorted again before anyone read it. The people at each station knew their own part, and the pipe.

We'll send something through pparse now, and get off at every station.

> **The question.** You ask for one tensor in a file in a file in a file, and get one line back. Which parts of pparse had their hands on that request, and what did each of them do?

## The canister

Here is the request, and the answer:

```console
$ pparse get 'delivery.tar.gz#dat+gzip:/#ns+tar:/release.zip#ns+zip:/model.safetensors#ns+safetensors:/bias' --record steps
tensor @3:72+8 = 40003([["name", "bias"], ["dtype", "F32"], ["shape", [2]], ["data_offsets", [0, 8]], ["nbytes", 8]])
```

It's a gzip file. In it is a tar archive, in that a ZIP file, in that a Safetensors file, and in that a tensor called `bias`. The long name is a unipath, the address of one thing inside another.

<figure>

![Eight stations: command, discovery, resolver, scanner, driver, plugin, sources and codecs, store](../../diagrams/pparse-tour.svg)

<figcaption>The route. The dashed box is passed once for each layer of the file.</figcaption>
</figure>

The option `--record` saved every message between the host and its plugins, one file for each plugin that did something. It's our luggage tag:

```console
$ ls steps
deflate.steps
gzip.steps
json.steps
safetensors.steps
tar.steps
zip.steps
```

Six plugins had a part in one line of output. Let's see how they got the job.

## Stop 1: the command

**Where:** `rust/pparse-host`. **Promises:** options in, text out, and an exit code that a script can use.

This is the thinnest part of all. It reads what you typed, asks the other parts for what it needs, and prints. There's no format in it and no decision about files. If you wanted a graphical pparse, this is the only station you'd replace.

It does make one important choice: the limits. How much work may one step do? How deep should we load? These come from options such as `--budget` and `--depth`, and they're handed down from here. No part below ever asks the user anything.

## Stop 2: discovery

**Where:** `rust/pparse-platform/src/discovery.rs`. **Promises:** a list of usable plugins, and a reason for each one that isn't.

pparse has no built-in list of formats. When it starts, it looks through folders for files that could be plugins, and asks each what it is:

```console
$ pparse plugins | head -5
bzip2 0.1.0 native
conformance 0.1.0 native
deepcabac 0.1.0 native
deflate 0.1.0 native
example 0.1.0 native
```

The answer is the plugin's **manifest**: its name, its version, the endings and signatures of its files, and what it promises to be able to do. Asking dozens of plugins on each start would be slow, so the manifest is remembered along with a checksum of the plugin file. If the file changes, the memory of it is worthless and the plugin is asked again.

*What can go wrong here?* A folder can hold a broken plugin, or two with the same name. Discovery must never fail because of one bad file, and it must never keep quiet about it either. A format that "suddenly isn't recognized" is miserable to track down if the one message that would explain it was swallowed.

## Stop 3: the resolver

**Where:** `rust/pparse-core/src/driver/resolve.rs`. **Promises:** one node for a unipath, or an error that says how far it got.

The resolver cuts the address at the `#` signs and works from left to right. The first part names a file, so a file is opened. Each part after that names a way of looking (`ns+tar`: as a tar archive) and a path (`/release.zip`).

For each part, it does the same thing. Load just enough of the current object to find the name. Step into what the name leads to. Go on with the next part. It doesn't load `release.zip` before it knows that there is one, and it never loads that entry's neighbors.

How much this matters shows in a larger file. Here is a tensor from the middle of a GGUF model of 105 MB. It took 1.6 MB of reading, nearly all of it for the model's vocabulary, which comes before the list of tensors:

```console
$ pparse get 'smol-Q4_K_M.gguf#ns+gguf:/blk.15.attn_q.weight' --stats 2>&1 | sed 's/ peak.*//'
bytes_read=1638400
tensor @1:68968000+228096 = 40003([["name", "blk.15.attn_q.weight"], ["dtype", "Q5_0"], ["ggml_type", 6], ["dims", [576, 576]], ["shape", [576, 576]], ["offset", 67182336], ["nbytes", 228096]])
```

## Stop 4: the scanner

**Where:** `rust/pparse-core/src/scanner.rs`. **Promises:** the plugin that fits these bytes best, or a list if several fit equally well.

A unipath says what each layer is, so the resolver could manage on its own. But try it without all those names, with `pparse parse`, and somebody has to recognize a gzip file when they see one. That's the scanner, and it works from the manifests alone.

It has three kinds of evidence, from weak to strong. The ending of the name fits. A **signature** fits, which means certain bytes at a certain place. Or the plugin has taken a look inside and says it's one of its own. The last kind is needed when formats are built on other formats: a PyTorch file is a perfectly good ZIP file, and only a look at the list of its entries tells you more.

*What can go wrong?* That look inside runs a parser on a file nobody has identified yet. So it's kept short: eight steps and 256 KiB at most. After that the answer is no.

## Stop 5: the driver

**Where:** `rust/pparse-core/src/driver.rs`. **Promises:** steps in the right order, checked and committed.

Here is the engine room. The driver has a node that wants loading and a plugin that knows how. It calls the plugin for a step, checks what comes back, writes it down, fetches what was asked for and calls again.

It was busy, even for our small file. The recordings know how busy:

```console
$ for p in deflate gzip tar zip safetensors json; do pparse replay steps/$p.steps --plugin $p; done
4 step(s) in 2 context(s) replayed against deflate
12 step(s) in 1 context(s) replayed against gzip
8 step(s) in 1 context(s) replayed against tar
16 step(s) in 1 context(s) replayed against zip
13 step(s) in 1 context(s) replayed against safetensors
2 step(s) in 1 context(s) replayed against json
```

(A replay sends the recorded questions to the plugin again and compares the answers. A **context** is one running copy of a plugin.) That's 55 exchanges for one line. They took a few thousandths of a second. The driver is the subject of a chapter of its own.

## Stop 6: a plugin

**Where:** `rust/plugins/`, one folder each. **Promises:** true statements about the bytes it was shown.

Each of our six plugins was called for its own layer and knew nothing of the others. The tar parser found a header at byte 0 that announces a file of 201 bytes named `release.zip`. It wrote down a node with that name and place, and a remark: "something that isn't mine is at 512, 201 bytes long". That was all. Its work was done before anybody knew that the something was a ZIP file.

How does a plugin come to be running at all? That's up to three **loaders**, one for each kind: shared library, WebAssembly module, process. All three offer the driver the same single function: here are the bytes of a message, give me the bytes of the answer. The driver doesn't know which kind it's talking to.

## Stop 7: sources and codecs

**Where:** `rust/pparse-platform/src/lib.rs` for files, `rust/pparse-core/src/driver/derive.rs` for decoded data. **Promises:** the bytes at a place, or how many of them there are.

A **source** is a numbered row of bytes that can be read at any place. Our request used three. The answer gives it away: the tensor is at `@3:72+8`, which means source 3, offset 72, eight bytes long.

- Source 1 is the file on the disk.
- Source 2 is what comes out when you unpack the gzip. It's the tar archive.
- Source 3 is what comes out when you unpack the entry `model.safetensors` of the ZIP file.

And `release.zip`? It isn't packed again inside the tar archive, so it needs no source of its own. It's a stretch of source 2.

Sources 2 and 3 are nowhere on your disk. They're recipes: "source 1 from byte 10 on, through `deflate`". When somebody reads from them, the codec runs as far as it has to. The parsers on top don't notice. The Safetensors parser asked for bytes 0 to 7 of source 3 just as it would ask for the first bytes of a file.

## Stop 8: the store

**Where:** `rust/pparse-core/src/store.rs`. **Promises:** what was once written down can be found again.

Every node that a plugin reported is here: what it is, where it is, whose child it is, who said so, and what's wrong with it if anything is. Our request left more behind than it printed. Counted by kind, it's this:

```console
$ pparse get 'delivery.tar.gz#dat+gzip:/#ns+tar:/release.zip#ns+zip:/model.safetensors#ns+safetensors:/bias' --dump json | python3 rows.py
1 header
3 source
22 node
2 fixed
5 thunk
1 end
```

The nodes on the way are all there, and so are the three sources with their recipes. (A `thunk` is a note that something could be loaded and what with.) Ask for a second tensor in the same session and most of the trip isn't needed again.

Only the host writes to the store. A plugin says "add a node here", and the driver checks if it may before the store hears of it.

## Back to daylight

The resolver has its node. It hands it to the command, the command prints it, and the canister pops out of the pipe.

Notice what never happened. No station skipped another. The tar parser never spoke to the ZIP parser. The scanner never read the disk. The store never called a plugin. Each knew its neighbors, and knew them only by what they promise.

> **Rule.** You can understand a part if you know what it promises and what it's allowed to know. If you need to know how its neighbors work, the cut is in the wrong place.

## Summary

The command reads the request, discovery knows the plugins, and the resolver takes the address apart. For each layer, the scanner says which parser fits, the driver runs its steps, sources and codecs supply bytes, and the store keeps the findings. Six plugins took part without knowing of one another.

Next, we'll see where all of this is in the source code.

## Try it

1. Run the request with a typing mistake in the last name (`/biass`). Which station complains? *(The resolver: it's the only one that knows what you were looking for.)*
2. Run `pparse parse delivery.tar.gz --record all`. Which plugins took part this time, and which station did more work than before?
3. The unipath leads into the ZIP file, but the file in it has been damaged. At which stops could that be noticed?
