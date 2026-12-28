/* Veri C runtime, included at the top of every generated program.
 * Every operation here has defined behavior in C11. Runtime errors print
 * the same message as the Veri interpreter and exit with code 101. */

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
#define VERI_RT static inline __attribute__((unused))
#else
#define VERI_RT static inline
#endif

/* State of the whole program. A large program may be compiled in parts
   (VERI_SPLIT, see veri-cli src/cc.rs): one part (VERI_PART_MAIN) then
   holds the state and the others refer to it. */
#if defined(VERI_SPLIT) && !defined(VERI_PART_MAIN)
#define VERI_STATE(type, name, ...) extern type name
#elif defined(VERI_SPLIT)
#define VERI_STATE(type, name, ...) type name = __VA_ARGS__
#else
#define VERI_STATE(type, name, ...) static type name = __VA_ARGS__
#endif

/* With tasks on threads (VERI_THREADS, `veri build --target c --threads`),
   the state of the running task is each thread's own (VERI_TLS), and the
   state tasks share, with printing, is behind one mutex (VERI_LOCK);
   runtime_threads.c runs the tasks. */
#ifdef VERI_THREADS
#include <pthread.h>
#define VERI_TLS _Thread_local
VERI_STATE(pthread_mutex_t, veri_mutex, PTHREAD_MUTEX_INITIALIZER);
VERI_STATE(pthread_mutex_t, veri_trap_mutex, PTHREAD_MUTEX_INITIALIZER);
#define VERI_LOCK() pthread_mutex_lock(&veri_mutex)
#define VERI_UNLOCK() pthread_mutex_unlock(&veri_mutex)
#else
#define VERI_TLS
#define VERI_LOCK() ((void)0)
#define VERI_UNLOCK() ((void)0)
#endif

typedef uint8_t veri_unit;

/* A string: bytes that are never changed, part of a buffer several
   strings may share. `owner` counts them; it is NULL for bytes that are
   never freed (a literal's). The buffer starts at the count. */
typedef struct {
    const char *ptr;
    int64_t len;
    int64_t *owner;
} veri_str;

/* Loop iterations started and calls made, for `steps` in contracts; not
   counted while a contract is checked (veri_spec > 0). */
VERI_STATE(VERI_TLS int64_t, veri_steps, 0);
VERI_STATE(VERI_TLS int, veri_spec, 0);

/* Locks the running task holds. A task runs to completion when it is
   spawned, so a held lock always belongs to the running task. */
VERI_STATE(VERI_TLS int64_t, veri_held, 0);
VERI_RT int64_t *veri_held_count(void) { return &veri_held; }

/* How deep calls may nest: 10000 unless the build sets it first
   (`veri build --target c --depth N`). */
#ifndef VERI_MAX_DEPTH
#define VERI_MAX_DEPTH 10000
#endif
VERI_STATE(VERI_TLS int64_t, veri_depth, 0);

/* Stop the program. With threads, the first task to stop does; any other
   waits here until the program has ended. */
VERI_RT void veri_stopping(void) {
#ifdef VERI_THREADS
    pthread_mutex_lock(&veri_trap_mutex);
#endif
}

VERI_RT _Noreturn void veri_trap(const char *loc, const char *msg) {
    veri_stopping();
    fflush(stdout);
    fprintf(stderr, "runtime error at %s: %s\n", loc, msg);
    exit(101);
}

VERI_RT void veri_enter(const char *site) {
    if (veri_depth >= VERI_MAX_DEPTH) {
        char msg[64];
        snprintf(msg, sizeof msg, "stack overflow: more than %d nested calls", VERI_MAX_DEPTH);
        veri_trap(site, msg);
    }
    veri_depth++;
}

VERI_RT void *veri_alloc(int64_t bytes) {
    void *p = malloc(bytes > 0 ? (size_t)bytes : 1);
    if (p == NULL) {
        fflush(stdout);
        fprintf(stderr, "runtime error: out of memory\n");
        exit(101);
    }
    return p;
}

/* ---- Checked integer arithmetic ---- */

VERI_RT int32_t veri_fit_i32(int64_t r, const char *loc, const char *msg) {
    if (r < INT32_MIN || r > INT32_MAX) {
        veri_trap(loc, msg);
    }
    return (int32_t)r;
}

VERI_RT int32_t veri_add_i32(int32_t a, int32_t b, const char *loc) {
    return veri_fit_i32((int64_t)a + b, loc, "integer overflow in `+` (i32)");
}

VERI_RT int32_t veri_sub_i32(int32_t a, int32_t b, const char *loc) {
    return veri_fit_i32((int64_t)a - b, loc, "integer overflow in `-` (i32)");
}

VERI_RT int32_t veri_mul_i32(int32_t a, int32_t b, const char *loc) {
    return veri_fit_i32((int64_t)a * b, loc, "integer overflow in `*` (i32)");
}

VERI_RT int32_t veri_div_i32(int32_t a, int32_t b, const char *loc) {
    if (b == 0) veri_trap(loc, "division by zero");
    if (a == INT32_MIN && b == -1) veri_trap(loc, "integer overflow in `/` (i32)");
    return a / b;
}

VERI_RT int32_t veri_rem_i32(int32_t a, int32_t b, const char *loc) {
    if (b == 0) veri_trap(loc, "division by zero");
    if (a == INT32_MIN && b == -1) veri_trap(loc, "integer overflow in `%` (i32)");
    return a % b;
}

VERI_RT int32_t veri_neg_i32(int32_t a, const char *loc) {
    if (a == INT32_MIN) veri_trap(loc, "integer overflow in `-` (i32)");
    return -a;
}

VERI_RT int64_t veri_add_i64(int64_t a, int64_t b, const char *loc) {
    if ((b > 0 && a > INT64_MAX - b) || (b < 0 && a < INT64_MIN - b)) {
        veri_trap(loc, "integer overflow in `+` (i64)");
    }
    return a + b;
}

VERI_RT int64_t veri_sub_i64(int64_t a, int64_t b, const char *loc) {
    if ((b < 0 && a > INT64_MAX + b) || (b > 0 && a < INT64_MIN + b)) {
        veri_trap(loc, "integer overflow in `-` (i64)");
    }
    return a - b;
}

VERI_RT int64_t veri_mul_i64(int64_t a, int64_t b, const char *loc) {
    bool overflow;
    if (a > 0) {
        overflow = b > 0 ? a > INT64_MAX / b : b < INT64_MIN / a;
    } else if (a < 0) {
        overflow = b > 0 ? a < INT64_MIN / b : (b != 0 && b < INT64_MAX / a);
    } else {
        overflow = false;
    }
    if (overflow) veri_trap(loc, "integer overflow in `*` (i64)");
    return a * b;
}

VERI_RT int64_t veri_div_i64(int64_t a, int64_t b, const char *loc) {
    if (b == 0) veri_trap(loc, "division by zero");
    if (a == INT64_MIN && b == -1) veri_trap(loc, "integer overflow in `/` (i64)");
    return a / b;
}

VERI_RT int64_t veri_rem_i64(int64_t a, int64_t b, const char *loc) {
    if (b == 0) veri_trap(loc, "division by zero");
    if (a == INT64_MIN && b == -1) veri_trap(loc, "integer overflow in `%` (i64)");
    return a % b;
}

VERI_RT int64_t veri_neg_i64(int64_t a, const char *loc) {
    if (a == INT64_MIN) veri_trap(loc, "integer overflow in `-` (i64)");
    return -a;
}

/* Check an array index; returns it for use. */
VERI_RT int64_t veri_byte(veri_str s, int64_t i, const char *loc) {
    if (i < 0 || i >= s.len) {
        char msg[128];
        snprintf(msg, sizeof msg, "byte %" PRId64 " is out of bounds for a string of length %" PRId64, i, s.len);
        veri_trap(loc, msg);
    }
    return (int64_t)(unsigned char)s.ptr[i];
}

VERI_RT int64_t veri_index(int64_t i, int64_t len, const char *loc) {
    if (i < 0 || i >= len) {
        char msg[128];
        snprintf(msg, sizeof msg, "index %" PRId64 " is out of bounds for an array of length %" PRId64, i, len);
        veri_trap(loc, msg);
    }
    return i;
}

/* Free a block. In a program with secrets (VERI_WIPE, set where the
   program uses `Secret`), every block is overwritten first, whatever it
   held: text made from a secret is no `Secret` to the C code. */
#ifdef VERI_WIPE
#ifdef __APPLE__
#include <malloc/malloc.h>
#define VERI_BLOCK_SIZE(p) malloc_size(p)
#else
#include <malloc.h>
#define VERI_BLOCK_SIZE(p) malloc_usable_size(p)
#endif
/* A block has at least the bytes asked for; the compiler, which knows how
   many those were, must not take the rest as out of bounds. */
#define VERI_WHOLE(p) __asm__ __volatile__("" : "+r"(p))
VERI_RT void veri_dispose(void *p) {
    if (p == NULL) return;
    VERI_WHOLE(p);
    memset(p, 0, VERI_BLOCK_SIZE(p));
    /* The compiler must not leave the writes out. */
    __asm__ __volatile__("" : : "r"(p) : "memory");
    free(p);
}
#else
#define veri_dispose free
#endif

VERI_RT void *veri_realloc(void *p, int64_t bytes) {
#ifdef VERI_WIPE
    /* The old block is wiped too, so it is never given back as it is. */
    VERI_WHOLE(p);
    size_t had = p == NULL ? 0 : VERI_BLOCK_SIZE(p), want = bytes > 0 ? (size_t)bytes : 1;
    if (had >= want) return p;
    void *q = malloc(want);
    if (q != NULL && p != NULL) {
        memcpy(q, p, had);
        veri_dispose(p);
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

/* Frees wait while the body of a function whose `ensures` reads a
   parameter it owns runs (decision 279): that check then reads the
   parameter's arrays as they are after the body, as the interpreter does,
   even those the body let go of. They are freed when the outermost such
   function has checked its `ensures`. */
typedef struct {
    void *block;
    bool counted; /* a string's buffer or a cell: its count goes down then */
} veri_later;
VERI_STATE(VERI_TLS int64_t, veri_defer, 0);
VERI_STATE(VERI_TLS veri_later *, veri_deferred, NULL);
VERI_STATE(VERI_TLS int64_t, veri_deferred_len, 0);
VERI_STATE(VERI_TLS int64_t, veri_deferred_cap, 0);

VERI_RT void veri_wait_free(void *p, bool counted) {
    if (veri_deferred_len == veri_deferred_cap) {
        veri_deferred_cap = veri_deferred_cap * 2 + 16;
        veri_deferred = veri_realloc(veri_deferred, veri_deferred_cap * (int64_t)sizeof(veri_later));
    }
    veri_deferred[veri_deferred_len++] = (veri_later){p, counted};
}

VERI_RT void veri_free(void *p) {
    if (veri_defer == 0) veri_dispose(p);
    else veri_wait_free(p, false);
}

/* ---- Strings' buffers and cells ----
   A local, field or element holding a string counts in its buffer
   (veri-codegen-c src/counts.rs). A string a statement has made or read
   is held by the pool, one entry each, until the statement ends:
   `veri_drain` lets go of what came in after `mark`.

   A cell (`Shared[T]`, locks and channels) is counted the same way. It
   starts with its count and the function that lets go of what it holds;
   the pool and the waiting list mark its address by adding one. */
typedef struct {
    int64_t count;
    void (*end)(void *cell);
} veri_cell;

#ifdef VERI_THREADS
#define VERI_COUNT_UP(n) ((void)__atomic_fetch_add((n), 1, __ATOMIC_RELAXED))
#define VERI_COUNT_DOWN(n) __atomic_sub_fetch((n), 1, __ATOMIC_ACQ_REL)
#else
#define VERI_COUNT_UP(n) ((void)++*(n))
#define VERI_COUNT_DOWN(n) (--*(n))
#endif

VERI_STATE(VERI_TLS void **, veri_pool, NULL);
VERI_STATE(VERI_TLS int64_t, veri_pool_len, 0);
VERI_STATE(VERI_TLS int64_t, veri_pool_cap, 0);

/* One place fewer keeps `owner`: free it if that was the last. */
VERI_RT void veri_count_down(void *owner) {
    if (((uintptr_t)owner & 1) == 0) {
        if (VERI_COUNT_DOWN((int64_t *)owner) == 0) veri_dispose(owner);
        return;
    }
    veri_cell *cell = (veri_cell *)(void *)((char *)owner - 1);
    if (VERI_COUNT_DOWN(&cell->count) == 0) cell->end(cell);
}

VERI_RT void veri_let_go(void *owner) {
    if (owner == NULL) return;
    if (veri_defer > 0) veri_wait_free(owner, true);
    else veri_count_down(owner);
}

VERI_RT void vdrop_str(veri_str s) { veri_let_go(s.owner); }

VERI_RT void vdrop_cell(void *cell) {
    if (cell != NULL) veri_let_go((char *)cell + 1);
}

/* What to do with each string of a value: count it for a place that
   keeps it; count it for the pool; or leave the count a place had to the
   pool. */
enum { VERI_KEEP, VERI_HOLD, VERI_GIVE };

VERI_RT void veri_keep(int64_t *count, void *owner, int how) {
    if (how != VERI_GIVE) VERI_COUNT_UP(count);
    if (how == VERI_KEEP) return;
    if (veri_pool_len == veri_pool_cap) {
        veri_pool_cap = veri_pool_cap * 2 + 64;
        veri_pool = veri_realloc(veri_pool, veri_pool_cap * (int64_t)sizeof *veri_pool);
    }
    veri_pool[veri_pool_len++] = owner;
}

VERI_RT void vkeep_str(veri_str s, int how) {
    if (s.owner != NULL) veri_keep(s.owner, s.owner, how);
}

VERI_RT void vkeep_cell(void *cell, int how) {
    if (cell != NULL) veri_keep(&((veri_cell *)cell)->count, (char *)cell + 1, how);
}

VERI_RT void veri_drain(int64_t mark) {
    while (veri_pool_len > mark) veri_let_go(veri_pool[--veri_pool_len]);
}

/* A thread ends: its lists go with it. */
VERI_RT void veri_thread_end(void) {
    veri_drain(0);
    veri_dispose(veri_pool);
    veri_dispose(veri_deferred);
    veri_pool = NULL;
    veri_deferred = NULL;
    veri_pool_cap = veri_deferred_cap = 0;
}

VERI_RT void veri_defer_end(void) {
    if (--veri_defer > 0) {
        return;
    }
    for (int64_t i = 0; i < veri_deferred_len; i++) {
        void *p = veri_deferred[i].block;
        if (veri_deferred[i].counted) veri_count_down(p);
        else veri_dispose(p);
    }
    veri_deferred_len = 0;
}

/* Check the bounds of a slice lo..hi of something of length len. */
VERI_RT void veri_slice_check(int64_t lo, int64_t hi, int64_t len, const char *what, const char *loc) {
    if (lo < 0 || hi < lo || hi > len) {
        char msg[160];
        snprintf(msg, sizeof msg, "slice %" PRId64 "..%" PRId64 " is out of bounds for %s of length %" PRId64, lo, hi,
                 what, len);
        veri_trap(loc, msg);
    }
}

/* ---- Contracts ---- */

VERI_RT void veri_check(bool ok, const char *loc, const char *msg) {
    if (!ok) veri_trap(loc, msg);
}

/* A `decreases` measure: at least 0, and smaller than last iteration. */
VERI_RT void veri_decreases(int64_t now, bool *has_prev, int64_t *prev, const char *loc, const char *text) {
    char msg[512];
    if (now < 0) {
        snprintf(msg, sizeof msg, "decreases failed: `%s` is negative (%" PRId64 ")", text, now);
        veri_trap(loc, msg);
    }
    if (*has_prev && now >= *prev) {
        snprintf(msg, sizeof msg, "decreases failed: `%s` did not decrease (was %" PRId64 ", now %" PRId64 ")",
                 text, *prev, now);
        veri_trap(loc, msg);
    }
    *has_prev = true;
    *prev = now;
}

/* ---- Strings and printing ---- */

VERI_RT bool veri_str_eq(veri_str a, veri_str b) {
    return a.len == b.len && memcmp(a.ptr, b.ptr, (size_t)a.len) == 0;
}

/* Equality in constant time for secrets: every byte is read, with no
   early exit, so the time does not depend on where they differ. */
VERI_RT bool veri_ct_eq(const void *a, int64_t na, const void *b, int64_t nb) {
    if (na != nb) return false;
    const volatile unsigned char *x = a, *y = b;
    unsigned char d = 0;
    for (int64_t i = 0; i < na; i++) d |= (unsigned char)(x[i] ^ y[i]);
    return d == 0;
}

/* True if byte offset i of s starts a character (or is the end). */
VERI_RT bool veri_char_boundary(veri_str s, int64_t i) {
    return i == 0 || i == s.len || (((unsigned char)s.ptr[i]) & 0xC0) != 0x80;
}

VERI_RT veri_str veri_str_slice(veri_str s, int64_t lo, int64_t hi, const char *loc) {
    veri_slice_check(lo, hi, s.len, "a string", loc);
    if (!veri_char_boundary(s, lo) || !veri_char_boundary(s, hi)) {
        char msg[160];
        snprintf(msg, sizeof msg, "slice %" PRId64 "..%" PRId64 " of a string does not fall on character boundaries",
                 lo, hi);
        veri_trap(loc, msg);
    }
    veri_str out = {s.ptr + lo, hi - lo, s.owner};
    return out;
}
