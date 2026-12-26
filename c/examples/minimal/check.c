/* Host-side check: load the library, call the entry, and run manifest and a step through the
 * C table, printing both messages as hex. */
#include <dlfcn.h>
#include <stdio.h>
#include <string.h>

#include "pparse_plugin_v1.h"

static void dump(const char *label, const uint8_t *base, uint64_t packed) {
    printf("%s ", label);
    for (uint32_t i = 0; i < PPARSE_PACKED_LENGTH_V1(packed); i++) printf("%02x", base[PPARSE_PACKED_OFFSET_V1(packed) + i]);
    printf("\n");
}

int main(int argc, char **argv) {
    void *lib = dlopen(argc > 1 ? argv[1] : "./libminimal_c.so", RTLD_NOW);
    if (!lib) { fprintf(stderr, "%s\n", dlerror()); return 1; }
    pparse_plugin_entry_v1 entry = (pparse_plugin_entry_v1)dlsym(lib, "pparse_plugin_v1_minimal_c");
    if (!entry) { fprintf(stderr, "no entry symbol\n"); return 1; }
    const struct pparse_plugin_v1 *t = entry();
    if (t->abi_version != PPARSE_ABI_VERSION_V1) return 1;
    pparse_context_v1 c = t->new_context();
    if (!c) return 1;
    uint64_t m = t->manifest(c);
    dump("manifest", t->arena_base(c), m);
    pparse_offset_v1 in = t->alloc(c, 4);
    if (!in) return 1;
    memcpy(t->arena_base(c) + in, "\xa0\xa0\xa0\xa0", 4); /* contents are ignored by this plugin */
    uint64_t out = t->step(c, in, 4);
    if (!out) return 1;
    dump("output", t->arena_base(c), out);
    if (t->step(c, 0, 4) != 0) { fprintf(stderr, "step accepted offset 0\n"); return 1; }
    t->free_context(c);
    return 0;
}
