# pparse-view

Looks into a file as pparse sees it: the tree of its nodes, the bytes of every layer, and the way between them. One **session** (a program, `rust/`) holds one parse.
The **views** (`web/`) are pages of their own that hang on it, and a shell shows them: the VS Code extension (`extension/`) today, a native app and a TUI later.
Design and plan: [docs/notes/gui-design](../../docs/notes/gui-design/README.md). Messages: [PROTOCOL.md](PROTOCOL.md).

`./build.sh` makes the VSIX, in `dist/` at the top of the workspace, with the program and the plugins in it (`--plugins` builds those first; `--help` tells the rest).
Install it with `code --install-extension FILE` and right-click a file: Open with pparse. To work on it:

    ./build.sh dev
    code --extensionDevelopmentPath="$PWD/extension"

| Keys | |
|---|---|
| Alt+Left, Alt+Right | to the encoded bytes, and back to the decoded ones |
| in the tree: arrows, Enter, letters | move, open and close, go to a name beside it |
| Shift+N | bookmark what is selected; a title and text can be added in the Notes view |
| Ctrl+F in the tree; then Enter, Shift+Enter (or F3) | search names, values and formats; the next, the one before |
| in the bytes: arrows, Enter, g, l | move, select the byte (again: one frame further out), go to an offset, lock |

**Notes** are saved by themselves in `~/.local/share/pparse-view/notes`, never beside the file. **Export** in the Notes view makes one file for another analyst, who opens it
like any other file. It has the tree as far as it was opened and all notes, but not the file and not its folder. pparse reads no parse of more than 64 MB again (some 650,000 nodes), so a larger
one is refused.

Tests: `./build.sh test`, or one by one: `./run-tests.sh` (session), `npm test` (views in Chrome; `CHROME` names another one), `node extension/test/editor.mjs` (the extension in a real editor, without a window).
Don't rebuild the plugins of pparse while they run.
