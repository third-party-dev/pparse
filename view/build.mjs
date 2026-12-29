// The views into dist/web, and the extension into extension/dist with a copy of the views.
import { build } from "esbuild";
import { cpSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
const at = (p) => new URL(p, import.meta.url).pathname;
const both = { bundle: true, logLevel: "warning", legalComments: "none" };
await Promise.all([
  build({ ...both, entryPoints: [at("web/src/main.ts")], outfile: at("extension/dist/web/view.js"), format: "iife", target: "es2022" }),
  build({ ...both, entryPoints: [at("extension/src/extension.ts")], outfile: at("extension/dist/extension.js"), format: "cjs", platform: "node", target: "node20", external: ["vscode"] }),
  ...["shell", "host"].map((n) => build({ ...both, entryPoints: [at(`app/web/${n}.ts`)], outfile: at(`app/dist/${n}.js`), format: "iife", target: "es2022", minify: n === "shell" })),
]);
mkdirSync(at("extension/dist/web"), { recursive: true });
// The dock library has its styles only in a script that puts them into the page, which the policy of the app's pages does not let it do.
const styles = /s\.textContent = ("(?:[^"\\\n]|\\.)*");/.exec(readFileSync(at("node_modules/dockview-core/dist/dockview-core.js"), "utf8"));
if (!styles?.[1].includes(".dv-tabs-container")) throw new Error("the styles of dockview-core are not where they were");
writeFileSync(at("app/dist/dock.css"), JSON.parse(styles[1]));
// The native app has them in its program.
cpSync(at("extension/dist/web/view.js"), at("app/dist/view.js"));
cpSync(at("web/src/style.css"), at("extension/dist/web/style.css"));
