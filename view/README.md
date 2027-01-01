# pparse-view

Looks into a file as pparse sees it: the tree of its nodes, the bytes of every layer, and the way between them. One **session** (a program, `rust/`) holds one parse.
The **views** (`web/`) are pages of their own that hang on it, and a shell shows them: the VS Code extension (`extension/`) or the native app (`app/`). The views for a terminal
(`rust/src/tui/`) are programs of their own. All that show the same file share its session, so they move together.
The native app also has an **Explorer** beside Tree. Mixed formats expose a collapsed italic *node-tree* with the complete parse and a namespace branch with names folded by slash, dot or both. The fold selector offers Auto and None too. The address bar above the dock shows the selected object's unipath. Ctrl+L edits it and Copy copies it. A location must be present in the loaded parse.

Run `pparse-view tui explorer FILE` for the terminal Explorer. Arrows move, Enter opens a branch, Backspace goes up, f cycles folding, Ctrl+F searches, Ctrl+L edits the address and y copies it. Each page holds 200 entries. Press m on an expanded branch to load the next page.

`pparse-view explore FILE [UNIPATH] [--json] [--depth N] [--fold SPEC]` lists the same projection for scripts. The default depth is 3 and the maximum is 64.

Messages: [PROTOCOL.md](PROTOCOL.md). It lives in the repository of pparse and has its version, but pparse needs nothing of it: a workspace of its own (`rust/`), which uses pparse's crates.

In the top folder of pparse, `./do build` builds the program with everything else, and `./do build-vsix` makes the VSIX in `dist/`, with the program and pparse's plugins in it. `./do build pparse-vsix` in yannt-ws
puts those of pparse-models in, too (`./build.sh --help` tells the rest). With docker or podman it is built to run on Ubuntu 22.04, Debian 12 and newer, on x86-64. It also works in code-server; files and notes are then those of the server.
Install it with `code --install-extension FILE` and right-click a file: Open with pparse. To work on it:

    ./build.sh dev
    code --extensionDevelopmentPath="$PWD/extension"

**Native app** (Linux): `./do build-app` makes a `.tar.gz` to unpack anywhere. It needs docker or podman to be built, and WebKitGTK 4.1 to run (Debian, Ubuntu: `libwebkit2gtk-4.1-0`).
`pparse-view-app FILE` opens a window; tabs are dragged to where one wants them, and the layout is kept.

**Terminal**, from the same package: `pparse-view tui FILE` opens all views in a window of tmux, `pparse-view tui VIEW FILE` one of them (`tree`, `bytes`, `map`, `details`,
`notes`, `overview`, `layers`) in any terminal. `?` shows the keys of a view, `[` and `]` go along the layers, `q` closes a view and `Q` all. A view that was closed comes back as it was if it is
started again while another one is open, or within 20 seconds. Clicks work in tmux with `set -g mouse on`. The bar at the right of the tree and the bytes shows where one is
and can be pulled; it is dotted while the end of a layer is not known (`m` finds it).

In VS Code and the app:

| Keys | |
|---|---|
| Alt+Left, Alt+Right | to the encoded bytes, and back to the decoded ones |
| in the tree: arrows, Enter, letters | move, open and close, go to a name beside it |
| Shift+N | bookmark what is selected; a title and text can be added in the Notes view |
| Ctrl+F in the tree; then Enter, Shift+Enter (or F3) | search names, values and formats; the next, the one before |
| Ctrl+F in the bytes; then Enter, Shift+Enter (or F3) | search text or bytes (`50 4b ?? 04`) in this layer; "all layers" goes on in the others |
| u, Shift+U in the bytes and the overview | to the next bytes that no row explains, and the ones before |
| in the overview: arrows, +, -, 0 | move, zoom, all of the layer |
| in the layers: arrows, Enter | move in a column, select the byte |
| in the bytes: arrows, Enter, g, l | move, select the byte (again: its parent, and after the outermost one with this byte the innermost again), go to an offset, lock |

**Overview** shows a whole layer in the width of the view, one lane for each level of the tree. What no parser explains is hatched. It knows the nodes that were opened, and says how many
were not.

**Bytes** have the scopes of the selection on top, from the file to the node; a click on one selects it. While one goes outward from a byte, the inner ones stay there, dimmed.

**Layers** has every layer from the file to the selection in a column of its own, with the same selection in each. The hatched bytes are those that the next layer was made from: a light
ribbon leads from them to all of it, a strong one to the marked bytes in it. A click on hatched bytes goes to their layer, as does one on the head of a column. One more click selects what
is there, and the way ends in this layer. A long chain scrolls sideways. In a terminal the columns stand side by side without ribbons.

**Where a value was read**: in the details, a value that is underlined leads to its bytes; one more click goes to the next place if the file says it twice, as zip does. The
other way, the line under the bytes says which value the clicked byte is part of. So far tar, zip, gzip and safetensors tell. The parser is asked for one node at a time, and
reads only its few bytes again; "Don't ask for places" in the details turns it off. In a terminal: `f` and `F` in the details.

**Notes** are saved by themselves in `~/.local/share/pparse-view/notes`, never beside the file. **Export** in the Notes view makes one file for another analyst, who opens it
like any other file. It has the tree as far as it was opened and all notes, but not the file and not its folder. pparse reads no parse of more than 64 MB again (some 650,000 nodes), so a larger
one is refused.

Tests: `./build.sh test`, or one by one: `./run-tests.sh` (session and terminal), `npm test` (views in Chrome; `CHROME` names another one), `app/run.sh test` (the
app in containers), `node extension/test/editor.mjs` (the extension in a real editor, without a window).
Don't rebuild the plugins of pparse while they run.
