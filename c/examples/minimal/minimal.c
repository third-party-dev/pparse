/* A minimal pparse plugin in C (ABI v1, spec/abi-v1.md), no libc and no dependencies.
 *
 * Plugin id "minimal_c": claims the extension ".minimal", reads nothing and finishes
 * every node at once having consumed 0 bytes. It has no fixed state, so it ignores
 * the "fixed" field of the input (a plugin with fixed state must keep it below the
 * arena watermark and compare the digest on later steps).
 *
 * Build:  make            (shared library, and a wasm module if clang can target wasm32)
 *         make check      (loads the library through the C table and checks its output)
 */
#include <stddef.h>
#include <stdint.h>

#include "pparse_plugin_v1.h"

/* ---- arenas ------------------------------------------------------------- */

#define ARENA_SIZE 65536u
#define MAX_CONTEXTS 16u
#define RESERVED 8u /* offset 0 is never a valid allocation */

struct arena {
    uint8_t bytes[ARENA_SIZE];
    uint32_t used;  /* end of the data in use */
    uint8_t live;
};

static struct arena arenas[MAX_CONTEXTS];

#ifdef __wasm__
/* In wasm an "offset" is an address in linear memory. */
#define BASE(a) ((uint32_t)(uintptr_t)(a)->bytes)
#else
#define BASE(a) 0u
#endif

static struct arena *lookup(pparse_context_v1 c) {
    if (c == 0 || c > MAX_CONTEXTS || !arenas[c - 1].live) return NULL;
    return &arenas[c - 1];
}

/* ---- a tiny canonical CBOR writer --------------------------------------- */

struct w {
    uint8_t *p;
    uint32_t n, cap;
    int bad;
};

static void put(struct w *w, uint8_t b) {
    if (w->n < w->cap) w->p[w->n++] = b; else w->bad = 1;
}

/* A head with the shortest argument encoding. */
static void head(struct w *w, uint8_t major, uint64_t arg) {
    uint8_t m = (uint8_t)(major << 5);
    int len = arg < 24 ? 0 : arg <= 0xff ? 1 : arg <= 0xffff ? 2 : arg <= 0xffffffffu ? 4 : 8;
    if (len == 0) { put(w, m | (uint8_t)arg); return; }
    put(w, m | (len == 1 ? 24 : len == 2 ? 25 : len == 4 ? 26 : 27));
    for (int i = len - 1; i >= 0; i--) put(w, (uint8_t)(arg >> (8 * i)));
}

static void text(struct w *w, const char *s) {
    size_t n = 0;
    while (s[n]) n++;
    head(w, 3, n);
    for (size_t i = 0; i < n; i++) put(w, (uint8_t)s[i]);
}

static void array(struct w *w, uint64_t n) { head(w, 4, n); }
static void map(struct w *w, uint64_t n) { head(w, 5, n); }
static void uint_(struct w *w, uint64_t v) { head(w, 0, v); }
static void null_(struct w *w) { put(w, 0xf6); }
static void bool_(struct w *w, int v) { put(w, v ? 0xf5 : 0xf4); }

/* ---- messages ------------------------------------------------------------ */

/* Output keys in canonical order (shorter first, then bytewise): ops, live, state, status, requests. */
static void write_output(struct w *w) {
    map(w, 5);
    text(w, "ops");      array(w, 0);
    text(w, "live");     bool_(w, 0);    /* the state is in this output, not kept here */
    text(w, "state");    uint_(w, 0);
    text(w, "status");   array(w, 2); text(w, "done"); uint_(w, 0);
    text(w, "requests"); array(w, 0);
}

/* Manifest keys in canonical order. */
static void write_manifest(struct w *w) {
    map(w, 11);
    text(w, "id");                   text(w, "minimal_c");
    text(w, "kind");                 text(w, "native");
    text(w, "roles");                array(w, 1); text(w, "parser");
    text(w, "version");              text(w, "0.1.0");
    text(w, "profiles");             array(w, 0);
    text(w, "abi-version");          uint_(w, 1);
    text(w, "architecture");         null_(w);
    text(w, "identification");
    map(w, 7);
    text(w, "rank");                 text(w, "extension");
    text(w, "magic");                array(w, 0);
    text(w, "claims");               array(w, 0);
    text(w, "container");            null_(w);
    text(w, "extensions");           array(w, 1); text(w, ".minimal");
    text(w, "supersedes");           array(w, 0);
    text(w, "load-policy");          array(w, 1); text(w, "identify");
    text(w, "unipath-drivers");      array(w, 0);
    text(w, "value-layout-cddl");    null_(w);
    text(w, "runtime-requirements"); array(w, 0);
}

/* ---- the plugin functions ------------------------------------------------ */

static pparse_context_v1 p_new(void) {
    for (uint32_t i = 0; i < MAX_CONTEXTS; i++) {
        if (!arenas[i].live) {
            arenas[i].live = 1;
            arenas[i].used = RESERVED;
            return i + 1;
        }
    }
    return 0;
}

static void p_free(pparse_context_v1 c) {
    struct arena *a = lookup(c);
    if (a) a->live = 0;
}

static pparse_offset_v1 p_alloc(pparse_context_v1 c, uint32_t length) {
    struct arena *a = lookup(c);
    if (!a || length > ARENA_SIZE - RESERVED) return 0;
    a->used = RESERVED + length; /* reset: no fixed state, so the watermark is RESERVED */
    return BASE(a) + RESERVED;
}

/* Writes a message after the input (or manifest) and returns offset << 32 | length. */
static uint64_t finish(struct arena *a, void (*write)(struct w *)) {
    struct w w = { a->bytes + a->used, 0, ARENA_SIZE - a->used, 0 };
    write(&w);
    if (w.bad) return 0;
    uint32_t off = BASE(a) + a->used;
    a->used += w.n;
    return ((uint64_t)off << 32) | w.n;
}

static uint64_t p_step(pparse_context_v1 c, pparse_offset_v1 offset, uint32_t length) {
    struct arena *a = lookup(c);
    if (!a) return 0;
    uint32_t rel = offset - BASE(a);
    if (rel < RESERVED || length > a->used - rel) return 0; /* not what alloc gave out */
    return finish(a, write_output);
}

static uint64_t p_manifest(pparse_context_v1 c) {
    struct arena *a = lookup(c);
    return a ? finish(a, write_manifest) : 0;
}

#ifndef __wasm__
static uint8_t *p_arena_base(pparse_context_v1 c) {
    struct arena *a = lookup(c);
    return a ? a->bytes : NULL;
}

static const struct pparse_plugin_v1 table = {
    PPARSE_ABI_VERSION_V1, p_new, p_free, p_alloc, p_step, p_manifest, p_arena_base,
};

/* The one exported symbol. Build with -fvisibility=hidden so nothing else is global. */
__attribute__((visibility("default")))
const struct pparse_plugin_v1 *pparse_plugin_v1_minimal_c(void) { return &table; }

#else
/* wasm: the same functions under their pparse_* export names; no imports. */
#define EXPORT(name) __attribute__((export_name(#name)))
EXPORT(pparse_abi_version) uint32_t pparse_abi_version(void) { return 1; }
EXPORT(pparse_new) uint32_t pparse_new(void) { return p_new(); }
EXPORT(pparse_free) void pparse_free(uint32_t c) { p_free(c); }
EXPORT(pparse_alloc) uint32_t pparse_alloc(uint32_t c, uint32_t n) { return p_alloc(c, n); }
EXPORT(pparse_step) uint64_t pparse_step(uint32_t c, uint32_t o, uint32_t n) { return p_step(c, o, n); }
EXPORT(pparse_manifest) uint64_t pparse_manifest(uint32_t c) { return p_manifest(c); }
#endif
