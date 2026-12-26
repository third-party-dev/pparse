// The views into dist/web, and the extension into extension/dist with a copy of the views.
import { build } from "esbuild";
import { cpSync, mkdirSync } from "node:fs";
const at = (p) => new URL(p, import.meta.url).pathname;
const both = { bundle: true, logLevel: "warning", legalComments: "none" };
await Promise.all([
  build({ ...both, entryPoints: [at("web/src/main.ts")], outfile: at("extension/dist/web/view.js"), format: "iife", target: "es2022" }),
  build({ ...both, entryPoints: [at("extension/src/extension.ts")], outfile: at("extension/dist/extension.js"), format: "cjs", platform: "node", target: "node20", external: ["vscode"] }),
]);
mkdirSync(at("extension/dist/web"), { recursive: true });
cpSync(at("web/src/style.css"), at("extension/dist/web/style.css"));
