// For editor.mjs: opens a file with pparse when the editor has started, as a person would from the menu.
const vscode = require("vscode");
exports.activate = () => {
  if (process.env.PPARSE_VIEW_FILE) void vscode.commands.executeCommand("pparseView.open", vscode.Uri.file(process.env.PPARSE_VIEW_FILE));
};
