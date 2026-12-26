# pparse view

Looks into a file as pparse sees it: the tree of its nodes, the bytes of every layer (also what a codec made), and the way between them.

Right-click a file and choose **Open with pparse**. The tree, the bytes, the map of the layers and the details are editors of their own, which you can dock as you like.
Alt+Left goes to the encoded bytes, Alt+Right back to the decoded ones.

Shift+N bookmarks what is selected, and Ctrl+F searches the tree. Your notes stay on this computer until you export them: **Export** in the Notes view makes one file with the
parse and the notes for somebody else, who opens it with pparse, too.

The program that reads the files and the plugins of pparse are in the extension. `pparseView.program` and `pparseView.plugins` name others.
