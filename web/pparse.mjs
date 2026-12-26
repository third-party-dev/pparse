// The JavaScript embedder of pparse-web (yannt-bf5g; plan 10): the platform layer in a browser, or in node for the tests.
//
//   const host = await createHost(hostWasmBytes, {json: jsonWasmBytes, safetensors: safetensorsWasmBytes});
//   const {code, dump} = host.parse(bytesOfTheFile, {name: "model.safetensors"});
//
// `dump` is the binary dump (`pparse parse --dump bin`); `decodeDump` turns it into records for display. The source is a Uint8Array
// here; reading ranges on demand (File.slice or HTTP ranges) needs synchronous reads, so in a page it runs in a Worker (demo.html).
// Each plugin context is a fresh instance of its module, with no imports, as the native host runs WASM plugins. There is no fuel:
// a plugin that never returns blocks the Worker, which the page can terminate.

export async function createHost(hostBytes, pluginBytes) {
  const modules = {};
  for (const [id, bytes] of Object.entries(pluginBytes)) modules[id] = await WebAssembly.compile(bytes);
  const contexts = new Map();
  let next = 1;
  let source = new Uint8Array(0);
  let host;
  const mem = () => new Uint8Array(host.exports.memory.buffer);
  const text = (p, n) => new TextDecoder().decode(mem().subarray(p, p + n));

  function newContext(id) {
    const m = modules[id];
    if (!m) return null;
    const inst = new WebAssembly.Instance(m, {});
    if (inst.exports.pparse_abi_version() !== 1) return null;
    const handle = inst.exports.pparse_new();
    if (!handle) return null;
    return { inst, handle, out: null };
  }
  // The output of a step or the manifest: `offset << 32 | length` in the plugin's memory, 0 for none.
  function readPacked(ctx, packed) {
    packed = BigInt.asUintN(64, BigInt(packed));
    if (packed === 0n) return null;
    const off = Number(packed >> 32n), len = Number(packed & 0xffffffffn);
    const pm = new Uint8Array(ctx.inst.exports.memory.buffer);
    if (off === 0 || off + len > pm.length) return null;
    return pm.slice(off, off + len);
  }

  const imports = {
    pparse: {
      source_read(offset, length, dst) {
        const at = Number(offset);
        const got = source.subarray(Math.min(at, source.length), Math.min(at + length, source.length));
        mem().set(got, dst);
        return got.length;
      },
      plugin_new(p, n) {
        const ctx = newContext(text(p, n));
        if (!ctx) return -1;
        const h = next++;
        contexts.set(h, ctx);
        return h;
      },
      plugin_step(h, p, n) {
        const ctx = contexts.get(h);
        try {
          const e = ctx.inst.exports;
          const off = e.pparse_alloc(ctx.handle, n);
          if (off <= 0) return -1;
          new Uint8Array(e.memory.buffer).set(mem().subarray(p, p + n), off);
          ctx.out = readPacked(ctx, e.pparse_step(ctx.handle, off, n));
          return ctx.out ? ctx.out.length : -1;
        } catch (err) {
          return -1; // a trap ends this context, as on the native host
        }
      },
      plugin_take(h, dst) {
        mem().set(contexts.get(h).out, dst);
      },
      plugin_free(h) {
        contexts.delete(h);
      },
    },
  };
  host = (await WebAssembly.instantiate(hostBytes, imports)).instance;
  const e = host.exports;

  function put(bytes) {
    const p = e.pparse_web_alloc(bytes.length);
    mem().set(bytes, p);
    return [p, bytes.length];
  }
  for (const id of Object.keys(modules)) {
    const ctx = newContext(id);
    const manifest = ctx && readPacked(ctx, ctx.inst.exports.pparse_manifest(ctx.handle));
    if (!manifest) throw new Error(`${id}: no manifest`);
    const [p, n] = put(manifest);
    const ok = e.pparse_web_add_manifest(p, n);
    e.pparse_web_free(p, n);
    if (ok !== 0) throw new Error(`${id}: the manifest does not decode`);
  }

  return {
    parse(bytes, { name = "", unipath = `file:///${encodeURIComponent(name)}`, parser = "" } = {}) {
      source = bytes;
      const enc = new TextEncoder();
      const args = [unipath, name, parser].map((s) => put(enc.encode(s)));
      const code = e.pparse_web_parse(...args.flat(), BigInt(bytes.length));
      for (const [p, n] of args) e.pparse_web_free(p, n);
      const packed = BigInt.asUintN(64, e.pparse_web_dump());
      const off = Number(packed >> 32n), len = Number(packed & 0xffffffffn);
      return { code, dump: mem().slice(off, off + len) };
    },
  };
}

// A small CBOR decoder for the dump (RFC 8949; what the dump uses: integers, strings, arrays, maps, tags, simple values, floats).
export function decodeDump(bytes) {
  let i = 0;
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  function arg(info) {
    if (info < 24) return info;
    if (info === 24) return bytes[i++];
    if (info === 25) { const v = view.getUint16(i); i += 2; return v; }
    if (info === 26) { const v = view.getUint32(i); i += 4; return v; }
    if (info === 27) { const v = view.getBigUint64(i); i += 8; return v <= BigInt(Number.MAX_SAFE_INTEGER) ? Number(v) : v; }
    throw new Error("indefinite lengths are not in the dump");
  }
  function item() {
    const b = bytes[i++], major = b >> 5, info = b & 31;
    if (major === 7) {
      if (info === 20) return false;
      if (info === 21) return true;
      if (info === 22) return null;
      if (info === 25) { const h = view.getUint16(i); i += 2; return halfToFloat(h); }
      if (info === 26) { const v = view.getFloat32(i); i += 4; return v; }
      if (info === 27) { const v = view.getFloat64(i); i += 8; return v; }
      return { simple: info };
    }
    const n = arg(info);
    switch (major) {
      case 0: return n;
      case 1: return typeof n === "bigint" ? -1n - n : -1 - n;
      case 2: { const v = bytes.slice(i, i + n); i += n; return v; }
      case 3: { const v = new TextDecoder().decode(bytes.subarray(i, i + n)); i += n; return v; }
      case 4: return Array.from({ length: n }, item);
      case 5: { const m = []; for (let k = 0; k < n; k++) m.push([item(), item()]); return Object.fromEntries(m.map(([a, b]) => [String(a), b])); }
      case 6: return { tag: n, value: item() };
    }
  }
  const out = [];
  while (i < bytes.length) out.push(item());
  return out;
}

function halfToFloat(h) {
  const s = h & 0x8000 ? -1 : 1, e = (h >> 10) & 31, f = h & 1023;
  if (e === 0) return s * 2 ** -14 * (f / 1024);
  if (e === 31) return f ? NaN : s * Infinity;
  return s * 2 ** (e - 15) * (1 + f / 1024);
}
