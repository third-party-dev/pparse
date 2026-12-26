// The Worker of demo.html (yannt-bf5g): loads pparse-web and the plugins next to the page, parses the file it is sent, and posts
// back the exit code and the records of the dump. A Worker, because WebAssembly.Instance of a large module is refused on a page's
// main thread, and because a plugin that never returns must not block the page.
import { createHost, decodeDump } from "./pparse.mjs";

const fetchBytes = async (url) => {
  const r = await fetch(url);
  if (!r.ok) throw new Error(`${url}: ${r.status}`);
  return new Uint8Array(await r.arrayBuffer());
};
const ready = (async () => {
  const ids = new TextDecoder().decode(await fetchBytes("plugins/list.txt")).split(/\s+/).filter(Boolean);
  const plugins = Object.fromEntries(await Promise.all(ids.map(async (id) => [id, await fetchBytes(`plugins/${id}.wasm`)])));
  return createHost(await fetchBytes("pparse_web.wasm"), plugins);
})();

self.onmessage = async ({ data: file }) => {
  try {
    const host = await ready;
    const started = performance.now();
    const { code, dump } = host.parse(new Uint8Array(await file.arrayBuffer()), { name: file.name });
    self.postMessage({ code, ms: performance.now() - started, records: decodeDump(dump) });
  } catch (err) {
    self.postMessage({ error: String(err) });
  }
};
