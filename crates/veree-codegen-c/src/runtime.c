/* Veree C runtime, included at the top of every generated program.
 * Every operation here has defined behavior in C11. Runtime errors print
 * the same message as the Veree interpreter and exit with code 101. */

/* The POSIX functions runtime_system.c uses, under -std=c11 on Linux. */
#if defined(__linux__) && !defined(_GNU_SOURCE)
#define _GNU_SOURCE
#endif

/* Each operation on floats rounds, as on every target: `a * b + c` is not
   made one operation that rounds once. (GCC does so with -std=c11.) */
#ifdef __clang__
#pragma STDC FP_CONTRACT OFF
#endif

#include <inttypes.h>
#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* Runtime functions: a program uses only some of them. */
#if defined(__GNUC__) || defined(__clang__)
#define VEREE_RT static inline __attribute__((unused))
#else
#define VEREE_RT static inline
#endif

/* State of the whole program. A large program may be compiled in parts
   (VEREE_SPLIT, see veree-cli src/cc.rs): one part (VEREE_PART_MAIN) then
   holds the state and the others refer to it. */
#if defined(VEREE_SPLIT) && !defined(VEREE_PART_MAIN)
#define VEREE_STATE(type, name, ...) extern type name
#elif defined(VEREE_SPLIT)
#define VEREE_STATE(type, name, ...) type name = __VA_ARGS__
#else
#define VEREE_STATE(type, name, ...) static type name = __VA_ARGS__
#endif

/* With tasks on threads (VEREE_THREADS, `veree build --target c --threads`),
   the state of the running task is each thread's own (VEREE_TLS), and the
   state tasks share, with printing, is behind one mutex (VEREE_LOCK);
   runtime_threads.c runs the tasks. */
#ifdef VEREE_THREADS
#include <pthread.h>
#define VEREE_TLS _Thread_local
VEREE_STATE(pthread_mutex_t, veree_mutex, PTHREAD_MUTEX_INITIALIZER);
VEREE_STATE(pthread_mutex_t, veree_trap_mutex, PTHREAD_MUTEX_INITIALIZER);
#define VEREE_LOCK() pthread_mutex_lock(&veree_mutex)
#define VEREE_UNLOCK() pthread_mutex_unlock(&veree_mutex)
#else
#define VEREE_TLS
#define VEREE_LOCK() ((void)0)
#define VEREE_UNLOCK() ((void)0)
#endif

typedef uint8_t veree_unit;

/* A string: bytes that are never changed, part of a buffer several
   strings may share. `owner` counts them; it is NULL for bytes that are
   never freed (a literal's). The buffer starts at the count. */
typedef struct {
    const char *ptr;
    int64_t len;
    int64_t *owner;
} veree_str;

/* Loop iterations started and calls made, for `steps` in contracts; not
   counted while a contract is checked (veree_spec > 0). */
VEREE_STATE(VEREE_TLS int64_t, veree_steps, 0);
VEREE_STATE(VEREE_TLS int, veree_spec, 0);

/* Locks the running task holds. A task runs to completion when it is
   spawned, so a held lock always belongs to the running task. */
VEREE_STATE(VEREE_TLS int64_t, veree_held, 0);
VEREE_RT int64_t *veree_held_count(void) { return &veree_held; }

/* How deep calls may nest: 10000 unless the build sets it first
   (`veree build --target c --depth N`). */
#ifndef VEREE_MAX_DEPTH
#define VEREE_MAX_DEPTH 10000
#endif

/* Stop the program. With threads, the first task to stop does; any other
   waits here until the program has ended. */
VEREE_RT void veree_stopping(void) {
#ifdef VEREE_THREADS
    pthread_mutex_lock(&veree_trap_mutex);
#endif
}

VEREE_RT _Noreturn void veree_trap(const char *loc, const char *msg) {
    veree_stopping();
    fflush(stdout);
    fprintf(stderr, "runtime error at %s: %s\n", loc, msg);
    exit(101);
}

VEREE_RT _Noreturn void veree_too_deep(const char *site) {
    char msg[64];
    snprintf(msg, sizeof msg, "stack overflow: more than %d nested calls", VEREE_MAX_DEPTH);
    veree_trap(site, msg);
}

/* A call at `depth`: the depth of the calls it makes. Each function hands
   its own on as an argument, which stays in a register; a counter in
   memory would be written twice by every call. */
VEREE_RT int64_t veree_enter(const char *site, int64_t depth) {
    if (depth >= VEREE_MAX_DEPTH) veree_too_deep(site);
    return depth + 1;
}

VEREE_RT void *veree_alloc(int64_t bytes) {
    void *p = malloc(bytes > 0 ? (size_t)bytes : 1);
    if (p == NULL) {
        fflush(stdout);
        fprintf(stderr, "runtime error: out of memory\n");
        exit(101);
    }
    return p;
}

/* ---- Checked integer arithmetic ---- */

VEREE_RT int32_t veree_fit_i32(int64_t r, const char *loc, const char *msg) {
    if (r < INT32_MIN || r > INT32_MAX) {
        veree_trap(loc, msg);
    }
    return (int32_t)r;
}

VEREE_RT int32_t veree_add_i32(int32_t a, int32_t b, const char *loc) {
    return veree_fit_i32((int64_t)a + b, loc, "integer overflow in `+` (i32)");
}

VEREE_RT int32_t veree_sub_i32(int32_t a, int32_t b, const char *loc) {
    return veree_fit_i32((int64_t)a - b, loc, "integer overflow in `-` (i32)");
}

VEREE_RT int32_t veree_mul_i32(int32_t a, int32_t b, const char *loc) {
    return veree_fit_i32((int64_t)a * b, loc, "integer overflow in `*` (i32)");
}

VEREE_RT int32_t veree_div_i32(int32_t a, int32_t b, const char *loc) {
    if (b == 0) veree_trap(loc, "division by zero");
    if (a == INT32_MIN && b == -1) veree_trap(loc, "integer overflow in `/` (i32)");
    return a / b;
}

VEREE_RT int32_t veree_rem_i32(int32_t a, int32_t b, const char *loc) {
    if (b == 0) veree_trap(loc, "division by zero");
    if (a == INT32_MIN && b == -1) veree_trap(loc, "integer overflow in `%` (i32)");
    return a % b;
}

VEREE_RT int32_t veree_neg_i32(int32_t a, const char *loc) {
    if (a == INT32_MIN) veree_trap(loc, "integer overflow in `-` (i32)");
    return -a;
}

VEREE_RT int64_t veree_add_i64(int64_t a, int64_t b, const char *loc) {
    int64_t r;
    if (__builtin_add_overflow(a, b, &r)) veree_trap(loc, "integer overflow in `+` (i64)");
    return r;
}

VEREE_RT int64_t veree_sub_i64(int64_t a, int64_t b, const char *loc) {
    int64_t r;
    if (__builtin_sub_overflow(a, b, &r)) veree_trap(loc, "integer overflow in `-` (i64)");
    return r;
}

VEREE_RT int64_t veree_mul_i64(int64_t a, int64_t b, const char *loc) {
    int64_t r;
    if (__builtin_mul_overflow(a, b, &r)) veree_trap(loc, "integer overflow in `*` (i64)");
    return r;
}

VEREE_RT int64_t veree_div_i64(int64_t a, int64_t b, const char *loc) {
    if (b == 0) veree_trap(loc, "division by zero");
    if (a == INT64_MIN && b == -1) veree_trap(loc, "integer overflow in `/` (i64)");
    return a / b;
}

VEREE_RT int64_t veree_rem_i64(int64_t a, int64_t b, const char *loc) {
    if (b == 0) veree_trap(loc, "division by zero");
    if (a == INT64_MIN && b == -1) veree_trap(loc, "integer overflow in `%` (i64)");
    return a % b;
}

VEREE_RT int64_t veree_neg_i64(int64_t a, const char *loc) {
    if (a == INT64_MIN) veree_trap(loc, "integer overflow in `-` (i64)");
    return -a;
}

/* Bit operations on two's complement numbers. Shifts move unsigned bits,
   which C defines, and come back without an out-of-range conversion. */
VEREE_RT int32_t veree_signed32(uint32_t x) {
    return x <= INT32_MAX ? (int32_t)x : -(int32_t)(UINT32_MAX - x) - 1;
}

VEREE_RT int64_t veree_signed64(uint64_t x) {
    return x <= INT64_MAX ? (int64_t)x : -(int64_t)(UINT64_MAX - x) - 1;
}

VEREE_RT int64_t veree_shift_amount(int64_t n, int64_t width, const char *loc) {
    if (n < 0 || n >= width) {
        char msg[128];
        snprintf(msg, sizeof msg, "shift amount %" PRId64 " is out of range 0..%" PRId64, n, width);
        veree_trap(loc, msg);
    }
    return n;
}

VEREE_RT int32_t veree_shl32(int32_t a, int64_t n) {
    return veree_signed32((uint32_t)a << n);
}

VEREE_RT int64_t veree_shl64(int64_t a, int64_t n) {
    return veree_signed64((uint64_t)a << n);
}

/* C leaves `>>` of a negative number open, so shift its complement. */
VEREE_RT int32_t veree_shr32(int32_t a, int64_t n) {
    return a < 0 ? ~(~a >> n) : a >> n;
}

VEREE_RT int64_t veree_shr64(int64_t a, int64_t n) {
    return a < 0 ? ~(~a >> n) : a >> n;
}

VEREE_RT int32_t veree_zshr32(int32_t a, int64_t n) {
    return veree_signed32((uint32_t)a >> n);
}

VEREE_RT int64_t veree_zshr64(int64_t a, int64_t n) {
    return veree_signed64((uint64_t)a >> n);
}

VEREE_RT int64_t veree_ones32(int32_t a) {
    return __builtin_popcount((uint32_t)a);
}

VEREE_RT int64_t veree_ones64(int64_t a) {
    return __builtin_popcountll((uint64_t)a);
}

/* Check an array index; returns it for use. */
VEREE_RT int64_t veree_byte(veree_str s, int64_t i, const char *loc) {
    if (i < 0 || i >= s.len) {
        char msg[128];
        snprintf(msg, sizeof msg, "byte %" PRId64 " is out of bounds for a string of length %" PRId64, i, s.len);
        veree_trap(loc, msg);
    }
    return (int64_t)(unsigned char)s.ptr[i];
}

VEREE_RT int64_t veree_index(int64_t i, int64_t len, const char *loc) {
    if (i < 0 || i >= len) {
        char msg[128];
        snprintf(msg, sizeof msg, "index %" PRId64 " is out of bounds for an array of length %" PRId64, i, len);
        veree_trap(loc, msg);
    }
    return i;
}

/* Free a block. In a program with secrets (VEREE_WIPE, set where the
   program uses `Secret`), every block is overwritten first, whatever it
   held: text made from a secret is no `Secret` to the C code. */
#ifdef VEREE_WIPE
#ifdef __APPLE__
#include <malloc/malloc.h>
#define VEREE_BLOCK_SIZE(p) malloc_size(p)
#else
#include <malloc.h>
#define VEREE_BLOCK_SIZE(p) malloc_usable_size(p)
#endif
/* A block has at least the bytes asked for; the compiler, which knows how
   many those were, must not take the rest as out of bounds. */
#define VEREE_WHOLE(p) __asm__ __volatile__("" : "+r"(p))
VEREE_RT void veree_dispose(void *p) {
    if (p == NULL) return;
    VEREE_WHOLE(p);
    memset(p, 0, VEREE_BLOCK_SIZE(p));
    /* The compiler must not leave the writes out. */
    __asm__ __volatile__("" : : "r"(p) : "memory");
    free(p);
}
#else
#define veree_dispose free
#endif

VEREE_RT void *veree_realloc(void *p, int64_t bytes) {
#ifdef VEREE_WIPE
    /* The old block is wiped too, so it is never given back as it is. */
    VEREE_WHOLE(p);
    size_t had = p == NULL ? 0 : VEREE_BLOCK_SIZE(p), want = bytes > 0 ? (size_t)bytes : 1;
    if (had >= want) return p;
    void *q = malloc(want);
    if (q != NULL && p != NULL) {
        memcpy(q, p, had);
        veree_dispose(p);
    }
#else
    void *q = realloc(p, bytes > 0 ? (size_t)bytes : 1);
#endif
    if (q == NULL) {
        fflush(stdout);
        fprintf(stderr, "runtime error: out of memory\n");
        exit(101);
    }
    return q;
}

/* ---- Arrays ----
   An array is a header (`ptr`, `len`, `cap`) and its elements. Those of a
   new array of at most VEREE_NEAR bytes come right after the header, in the
   same block; more, and those of an array that has grown, have a block of
   their own. `near` is the address after the header. */
#define VEREE_NEAR 256

/* The size of the block for a header and `bytes` of elements. */
VEREE_RT int64_t veree_block(int64_t header, int64_t bytes) {
    return bytes <= VEREE_NEAR ? header + bytes : header;
}

/* Where the elements of a new array go. */
VEREE_RT void *veree_elements(void *near, int64_t bytes) {
    return bytes <= VEREE_NEAR ? near : veree_alloc(bytes);
}

/* Room for `bytes` of elements, of which the first `used` are set. */
VEREE_RT void *veree_grow(void *near, void *ptr, int64_t used, int64_t bytes) {
    if (ptr != near) return veree_realloc(ptr, bytes);
    void *q = veree_alloc(bytes);
    if (used > 0) memcpy(q, ptr, (size_t)used);
    return q;
}

/* Frees wait while the body of a function whose `ensures` reads a
   parameter it owns runs (decision 279): that check then reads the
   parameter's arrays as they are after the body, as the interpreter does,
   even those the body let go of. They are freed when the outermost such
   function has checked its `ensures`. */
typedef struct {
    void *block;
    bool counted; /* a string's buffer or a cell: its count goes down then */
} veree_later;
VEREE_STATE(VEREE_TLS int64_t, veree_defer, 0);
VEREE_STATE(VEREE_TLS veree_later *, veree_deferred, NULL);
VEREE_STATE(VEREE_TLS int64_t, veree_deferred_len, 0);
VEREE_STATE(VEREE_TLS int64_t, veree_deferred_cap, 0);

VEREE_RT void veree_wait_free(void *p, bool counted) {
    if (veree_deferred_len == veree_deferred_cap) {
        veree_deferred_cap = veree_deferred_cap * 2 + 16;
        veree_deferred = veree_realloc(veree_deferred, veree_deferred_cap * (int64_t)sizeof(veree_later));
    }
    veree_deferred[veree_deferred_len++] = (veree_later){p, counted};
}

VEREE_RT void veree_free(void *p) {
    if (veree_defer == 0) veree_dispose(p);
    else veree_wait_free(p, false);
}

/* ---- Strings' buffers and cells ----
   A local, field or element holding a string counts in its buffer
   (veree-codegen-c src/counts.rs). A string a statement has made or read
   is held by the pool, one entry each, until the statement ends:
   `veree_drain` lets go of what came in after `mark`.

   A cell (`Shared[T]`, locks and channels) is counted the same way. It
   starts with its count and the function that lets go of what it holds;
   the pool and the waiting list mark its address by adding one. */
typedef struct {
    int64_t count;
    void (*end)(void *cell);
} veree_cell;

#ifdef VEREE_THREADS
#define VEREE_COUNT_UP(n) ((void)__atomic_fetch_add((n), 1, __ATOMIC_RELAXED))
#define VEREE_COUNT_DOWN(n) __atomic_sub_fetch((n), 1, __ATOMIC_ACQ_REL)
#else
#define VEREE_COUNT_UP(n) ((void)++*(n))
#define VEREE_COUNT_DOWN(n) (--*(n))
#endif

VEREE_STATE(VEREE_TLS void **, veree_pool, NULL);
VEREE_STATE(VEREE_TLS int64_t, veree_pool_len, 0);
VEREE_STATE(VEREE_TLS int64_t, veree_pool_cap, 0);

/* One place fewer keeps `owner`: free it if that was the last. */
VEREE_RT void veree_count_down(void *owner) {
    if (((uintptr_t)owner & 1) == 0) {
        if (VEREE_COUNT_DOWN((int64_t *)owner) == 0) veree_dispose(owner);
        return;
    }
    veree_cell *cell = (veree_cell *)(void *)((char *)owner - 1);
    if (VEREE_COUNT_DOWN(&cell->count) == 0) cell->end(cell);
}

VEREE_RT void veree_let_go(void *owner) {
    if (owner == NULL) return;
    if (veree_defer > 0) veree_wait_free(owner, true);
    else veree_count_down(owner);
}

VEREE_RT void vdrop_str(veree_str s) { veree_let_go(s.owner); }

VEREE_RT void vdrop_cell(void *cell) {
    if (cell != NULL) veree_let_go((char *)cell + 1);
}

/* What to do with each string of a value: count it for a place that
   keeps it; count it for the pool; or leave the count a place had to the
   pool. */
enum { VEREE_KEEP, VEREE_HOLD, VEREE_GIVE };

VEREE_RT void veree_keep(int64_t *count, void *owner, int how) {
    if (how != VEREE_GIVE) VEREE_COUNT_UP(count);
    if (how == VEREE_KEEP) return;
    if (veree_pool_len == veree_pool_cap) {
        veree_pool_cap = veree_pool_cap * 2 + 64;
        veree_pool = veree_realloc(veree_pool, veree_pool_cap * (int64_t)sizeof *veree_pool);
    }
    veree_pool[veree_pool_len++] = owner;
}

VEREE_RT void vkeep_str(veree_str s, int how) {
    if (s.owner != NULL) veree_keep(s.owner, s.owner, how);
}

VEREE_RT void vkeep_cell(void *cell, int how) {
    if (cell != NULL) veree_keep(&((veree_cell *)cell)->count, (char *)cell + 1, how);
}

VEREE_RT void veree_drain(int64_t mark) {
    while (veree_pool_len > mark) veree_let_go(veree_pool[--veree_pool_len]);
}

/* A thread ends: its lists go with it. */
VEREE_RT void veree_thread_end(void) {
    veree_drain(0);
    veree_dispose(veree_pool);
    veree_dispose(veree_deferred);
    veree_pool = NULL;
    veree_deferred = NULL;
    veree_pool_cap = veree_deferred_cap = 0;
}

VEREE_RT void veree_defer_end(void) {
    if (--veree_defer > 0) {
        return;
    }
    for (int64_t i = 0; i < veree_deferred_len; i++) {
        void *p = veree_deferred[i].block;
        if (veree_deferred[i].counted) veree_count_down(p);
        else veree_dispose(p);
    }
    veree_deferred_len = 0;
}

/* Check the bounds of a slice lo..hi of something of length len. */
VEREE_RT void veree_slice_check(int64_t lo, int64_t hi, int64_t len, const char *what, const char *loc) {
    if (lo < 0 || hi < lo || hi > len) {
        char msg[160];
        snprintf(msg, sizeof msg, "slice %" PRId64 "..%" PRId64 " is out of bounds for %s of length %" PRId64, lo, hi,
                 what, len);
        veree_trap(loc, msg);
    }
}

/* ---- Contracts ---- */

VEREE_RT void veree_check(bool ok, const char *loc, const char *msg) {
    if (!ok) veree_trap(loc, msg);
}

/* A `decreases` measure: at least 0, and smaller than last iteration. */
VEREE_RT void veree_decreases(int64_t now, bool *has_prev, int64_t *prev, const char *loc, const char *text) {
    char msg[512];
    if (now < 0) {
        snprintf(msg, sizeof msg, "decreases failed: `%s` is negative (%" PRId64 ")", text, now);
        veree_trap(loc, msg);
    }
    if (*has_prev && now >= *prev) {
        snprintf(msg, sizeof msg, "decreases failed: `%s` did not decrease (was %" PRId64 ", now %" PRId64 ")",
                 text, *prev, now);
        veree_trap(loc, msg);
    }
    *has_prev = true;
    *prev = now;
}

/* ---- Strings and printing ---- */

VEREE_RT bool veree_str_eq(veree_str a, veree_str b) {
    return a.len == b.len && memcmp(a.ptr, b.ptr, (size_t)a.len) == 0;
}

/* Equality in constant time for secrets: every byte is read, with no
   early exit, so the time does not depend on where they differ. */
VEREE_RT bool veree_ct_eq(const void *a, int64_t na, const void *b, int64_t nb) {
    if (na != nb) return false;
    const volatile unsigned char *x = a, *y = b;
    unsigned char d = 0;
    for (int64_t i = 0; i < na; i++) d |= (unsigned char)(x[i] ^ y[i]);
    return d == 0;
}

/* True if byte offset i of s starts a character (or is the end). */
VEREE_RT bool veree_char_boundary(veree_str s, int64_t i) {
    return i == 0 || i == s.len || (((unsigned char)s.ptr[i]) & 0xC0) != 0x80;
}

VEREE_RT veree_str veree_str_slice(veree_str s, int64_t lo, int64_t hi, const char *loc) {
    veree_slice_check(lo, hi, s.len, "a string", loc);
    if (!veree_char_boundary(s, lo) || !veree_char_boundary(s, hi)) {
        char msg[160];
        snprintf(msg, sizeof msg, "slice %" PRId64 "..%" PRId64 " of a string does not fall on character boundaries",
                 lo, hi);
        veree_trap(loc, msg);
    }
    veree_str out = {s.ptr + lo, hi - lo, s.owner};
    return out;
}
