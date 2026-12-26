#ifndef PPARSE_PLUGIN_V1_H
#define PPARSE_PLUGIN_V1_H

/* pparse plugin ABI v1. See spec/abi-v1.md.
 *
 * A native plugin with id <id> ([a-z][a-z0-9_]{0,62}) exports exactly one
 * global symbol, of type pparse_plugin_entry_v1:
 *
 *     const struct pparse_plugin_v1 *pparse_plugin_v1_<id>(void);
 */

#include <stdint.h>

#define PPARSE_ABI_VERSION_V1 1u

/* A context handle. Zero means failure. */
typedef uint32_t pparse_context_v1;
/* An offset into the context's arena, not a native pointer. Zero means failure. */
typedef uint32_t pparse_offset_v1;

/* Packed result of step and manifest: offset << 32 | length; zero means failure. */
#define PPARSE_PACKED_OFFSET_V1(packed) ((pparse_offset_v1)((uint64_t)(packed) >> 32))
#define PPARSE_PACKED_LENGTH_V1(packed) ((uint32_t)((uint64_t)(packed) & 0xffffffffu))

struct pparse_plugin_v1 {
    /* Must equal PPARSE_ABI_VERSION_V1. */
    uint32_t abi_version;
    /* Creates a context owning one arena. */
    pparse_context_v1 (*new_context)(void);
    /* Releases a context and its arena. */
    void (*free_context)(pparse_context_v1 context);
    /* Resets the arena above the fixed-state watermark and reserves room for the input. */
    pparse_offset_v1 (*alloc)(pparse_context_v1 context, uint32_t length);
    /* Decodes the Input at offset, runs, and returns the packed Output. */
    uint64_t (*step)(pparse_context_v1 context, pparse_offset_v1 offset, uint32_t length);
    /* Returns the packed CBOR manifest. */
    uint64_t (*manifest)(pparse_context_v1 context);
    /* Returns the arena's current base address; read again after alloc and step. */
    uint8_t *(*arena_base)(pparse_context_v1 context);
};

typedef const struct pparse_plugin_v1 *(*pparse_plugin_entry_v1)(void);

#endif
