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
| in the tree: arrows, Enter, letters | move, open and close, go to a name |
| in the bytes: arrows, Enter, g, l | move, select the byte (again: one frame further out), go to an offset, lock |

Tests: `./build.sh test`, or one by one: `./run-tests.sh` (session), `npm test` (views in Chrome; `CHROME` names another one), `node extension/test/editor.mjs` (the extension in a real editor, without a window).
Don't rebuild the plugins of pparse while they run.
