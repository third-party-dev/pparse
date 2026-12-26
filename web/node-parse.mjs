// node node-parse.mjs HOST.wasm PLUGIN_DIR FILE UNIPATH > dump.bin: run pparse-web in node, for the tests (yannt-bf5g).
// PLUGIN_DIR holds ID.wasm files. The exit code is the parse's (0 done, 1 failed, 3 waiting; 10 + -code for the others).
import { readFileSync, readdirSync } from "node:fs";
import { basename, join } from "node:path";
import { createHost } from "./pparse.mjs";

const [hostPath, pluginDir, file, unipath] = process.argv.slice(2);
const plugins = {};
for (const f of readdirSync(pluginDir)) if (f.endsWith(".wasm")) plugins[f.slice(0, -5)] = readFileSync(join(pluginDir, f));
const host = await createHost(readFileSync(hostPath), plugins);
const { code, dump } = host.parse(new Uint8Array(readFileSync(file)), { name: basename(file), unipath });
process.stdout.write(dump);
process.exitCode = code >= 0 ? code : 10 - code;
