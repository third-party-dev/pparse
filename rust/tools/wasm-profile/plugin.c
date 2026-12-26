/* Minimal ABI v1 export set for the WASM profile check (C, no libc). */
#include <stdint.h>

typedef uint32_t (*op_fn)(uint32_t);
static uint32_t add3(uint32_t x) { return x + 3; }
static uint32_t mul5(uint32_t x) { return x * 5; }
static op_fn volatile ops[2] = { add3, mul5 };

#define EXPORT(name) __attribute__((export_name(#name)))
EXPORT(pparse_abi_version) uint32_t pparse_abi_version(void) { return 1; }
EXPORT(pparse_new) uint32_t pparse_new(void) { return 1; }
EXPORT(pparse_free) void pparse_free(uint32_t context) { (void)context; }
EXPORT(pparse_alloc) uint32_t pparse_alloc(uint32_t context, uint32_t length) {
    return ops[context & 1](length) | 8;
}
EXPORT(pparse_step) uint64_t pparse_step(uint32_t context, uint32_t offset, uint32_t length) {
    (void)context;
    return ((uint64_t)offset << 32) | length;
}
EXPORT(pparse_manifest) uint64_t pparse_manifest(uint32_t context) { (void)context; return 0; }
