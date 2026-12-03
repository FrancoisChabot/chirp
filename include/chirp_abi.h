/*
 * Chirp Phase 1 FFI C ABI (provisional v0.2).
 *
 * Single-threaded, call-arena-scoped C API for native extensions and
 * `libchirp_std`. Native code MUST NOT retain `ChirpVal` handles, borrowed
 * pointers, or `ChirpCtx*` across calls, and MUST NOT unwind across the FFI
 * boundary.
 */

#ifndef CHIRP_ABI_H
#define CHIRP_ABI_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define CHIRP_ABI_VERSION 1u
#define CHIRP_VAL_INVALID ((ChirpVal)0u)

typedef struct ChirpCtx ChirpCtx;
typedef uint64_t ChirpVal;

typedef enum ChirpStatus {
    CHIRP_OK       = 0, /* normal return (result written to *out if non-void) */
    CHIRP_NO_VALUE = 1, /* normal procedure completion (void) */
    CHIRP_ERROR    = 2, /* trap as Chirp error (message set via set_error) */
    CHIRP_PANIC    = 3, /* trap as Chirp panic (message set via set_error) */
} ChirpStatus;

typedef enum ChirpValKind {
    CHIRP_KIND_INVALID = 0,
    CHIRP_KIND_BOOL    = 1,
    CHIRP_KIND_INT     = 2,
    CHIRP_KIND_CHAR    = 3,
    CHIRP_KIND_STRING  = 4,
    CHIRP_KIND_SEQ     = 5,
    CHIRP_KIND_RECORD  = 6,
    CHIRP_KIND_OTHER   = 7,
} ChirpValKind;

typedef ChirpStatus (*ChirpFfiFn)(
    ChirpCtx* ctx,
    size_t argc,
    const ChirpVal* argv,
    ChirpVal* out
);

struct ChirpCtx {
    uint32_t abi_version;
    uint32_t _reserved;
    void* _host;

    /* Constructors (return CHIRP_VAL_INVALID on invalid input) */
    ChirpVal (*make_bool)(ChirpCtx* ctx, bool value);
    ChirpVal (*make_i64)(ChirpCtx* ctx, int64_t value);
    ChirpVal (*make_u64)(ChirpCtx* ctx, uint64_t value);
    ChirpVal (*make_int_decimal)(ChirpCtx* ctx, const char* ascii_ptr, size_t len);
    ChirpVal (*make_char)(ChirpCtx* ctx, uint32_t code_point);
    ChirpVal (*make_string_utf8)(ChirpCtx* ctx, const char* utf8_ptr, size_t len);
    ChirpVal (*make_seq)(ChirpCtx* ctx, const ChirpVal* items, size_t len);
    ChirpVal (*make_record)(
        ChirpCtx* ctx,
        const char* const* keys,
        const size_t* key_lens,
        const ChirpVal* values,
        size_t len
    );

    /* Inspection & accessors (return false on mismatch / out-of-range / invalid handle) */
    ChirpValKind (*val_kind)(ChirpCtx* ctx, ChirpVal val);
    bool (*as_bool)(ChirpCtx* ctx, ChirpVal val, bool* out);
    bool (*as_i64)(ChirpCtx* ctx, ChirpVal val, int64_t* out);
    bool (*as_u64)(ChirpCtx* ctx, ChirpVal val, uint64_t* out);
    bool (*as_int_decimal)(ChirpCtx* ctx, ChirpVal val, const char** out_ptr, size_t* out_len);
    bool (*as_char)(ChirpCtx* ctx, ChirpVal val, uint32_t* out);
    bool (*as_string_utf8)(ChirpCtx* ctx, ChirpVal val, const char** out_ptr, size_t* out_len);
    bool (*seq_len)(ChirpCtx* ctx, ChirpVal val, size_t* out_len);
    bool (*seq_get)(ChirpCtx* ctx, ChirpVal val, size_t index, ChirpVal* out);
    bool (*record_has)(ChirpCtx* ctx, ChirpVal val, const char* key_ptr, size_t key_len, bool* out);
    bool (*record_get)(ChirpCtx* ctx, ChirpVal val, const char* key_ptr, size_t key_len, ChirpVal* out);
    bool (*record_len)(ChirpCtx* ctx, ChirpVal val, size_t* out_len);
    bool (*record_entry)(
        ChirpCtx* ctx,
        ChirpVal val,
        size_t index,
        const char** out_key_ptr,
        size_t* out_key_len,
        ChirpVal* out_val
    );

    /* Diagnostics */
    void (*set_error)(ChirpCtx* ctx, const char* utf8_ptr, size_t len);
};

#ifdef __cplusplus
}
#endif

#endif /* CHIRP_ABI_H */
