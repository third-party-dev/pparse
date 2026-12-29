# pparse view

Looks into a file as pparse sees it: the tree of its nodes, the bytes of every layer (also what a codec made), and the way between them.

Right-click a file and choose **Open with pparse**. The tree, the bytes, the overview, the map of the layers, the layers side by side and the details are editors of their own, which you can dock as you like.
Click the same byte again to go to the parent; after the outermost one with this byte comes the innermost again. Above the bytes are all scopes from the file to the selection, to click on.
Alt+Left goes to the encoded bytes, Alt+Right back to the decoded ones.
**Layers**, a tab behind the bytes, shows where the selection came from: a column for each layer, with ribbons from the encoded bytes to the decoded ones.

In the details, an underlined value leads to the bytes it was read from, for tar, zip, gzip and safetensors. The line under the bytes says which value the clicked byte is part of.

Shift+N bookmarks what is selected, and Ctrl+F searches the tree, or in the bytes for text and bytes like `50 4b ?? 04`. U goes to the next bytes that no parser explains.
The overview shows a whole layer at once, with these bytes hatched. Your notes stay on this computer until you export them: **Export** in the Notes view makes one file with the
parse and the notes for somebody else, who opens it with pparse, too.

The native app and the terminal views of pparse-view (`pparse-view tui FILE`) share the parse with VS Code if they show the same file.

The program that reads the files and the plugins of pparse are in the extension. `pparseView.program` and `pparseView.plugins` name others.
