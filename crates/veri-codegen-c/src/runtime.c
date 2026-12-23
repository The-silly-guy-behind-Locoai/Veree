/* Veri C runtime, included at the top of every generated program.
 * Every operation here has defined behavior in C11. Runtime errors print
 * the same message as the Veri interpreter and exit with code 101. */

/* The POSIX functions runtime_system.c uses, under -std=c11 on Linux. */
#if defined(__linux__) && !defined(_GNU_SOURCE)
#define _GNU_SOURCE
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
#define VERI_STATE(type, name, init) extern type name
#elif defined(VERI_SPLIT)
#define VERI_STATE(type, name, init) type name = init
#else
#define VERI_STATE(type, name, init) static type name = init
#endif

typedef uint8_t veri_unit;

typedef struct {
    const char *ptr;
    int64_t len;
} veri_str;

/* Loop iterations started and calls made, for `steps` in contracts; not
   counted while a contract is checked (veri_spec > 0). */
VERI_STATE(int64_t, veri_steps, 0);
VERI_STATE(int, veri_spec, 0);

/* Locks the running task holds. A task runs to completion when it is
   spawned, so a held lock always belongs to the running task. */
VERI_STATE(int64_t, veri_held, 0);
VERI_RT int64_t *veri_held_count(void) { return &veri_held; }

/* How deep calls may nest: 10000 unless the build sets it first
   (`veri build --target c --depth N`). */
#ifndef VERI_MAX_DEPTH
#define VERI_MAX_DEPTH 10000
#endif
VERI_STATE(int64_t, veri_depth, 0);

VERI_RT _Noreturn void veri_trap(const char *loc, const char *msg) {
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

VERI_RT void *veri_realloc(void *p, int64_t bytes) {
    void *q = realloc(p, bytes > 0 ? (size_t)bytes : 1);
    if (q == NULL) {
        fflush(stdout);
        fprintf(stderr, "runtime error: out of memory\n");
        exit(101);
    }
    return q;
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
    veri_str out = {s.ptr + lo, hi - lo};
    return out;
}

/* Lay out decimal digits whose first digit has decimal exponent `exp`,
 * the same way as the interpreter's format_f64. */
VERI_RT void veri_layout_f64(char *out, bool neg, const char *digits, int n, int exp) {
    char *o = out;
    if (neg) *o++ = '-';
    if (exp >= -5 && exp < 16) {
        if (exp >= 0) {
            int int_len = exp + 1;
            for (int i = 0; i < int_len; i++) *o++ = i < n ? digits[i] : '0';
            *o++ = '.';
            if (n > int_len) {
                for (int i = int_len; i < n; i++) *o++ = digits[i];
            } else {
                *o++ = '0';
            }
        } else {
            *o++ = '0';
            *o++ = '.';
            for (int i = 0; i < -exp - 1; i++) *o++ = '0';
            for (int i = 0; i < n; i++) *o++ = digits[i];
        }
        *o = '\0';
    } else {
        *o++ = digits[0];
        *o++ = '.';
        if (n > 1) {
            for (int i = 1; i < n; i++) *o++ = digits[i];
        } else {
            *o++ = '0';
        }
        snprintf(o, 8, "e%d", exp);
    }
}

/* True if the decimal number 0.d1d2...dn * 10^(exp+1) reads back as x. */
VERI_RT bool veri_reads_back(bool neg, const char *digits, int n, int exp, double x) {
    char buf[64];
    int k = 0;
    if (neg) buf[k++] = '-';
    buf[k++] = digits[0];
    buf[k++] = '.';
    for (int i = 1; i < n; i++) buf[k++] = digits[i];
    if (n == 1) buf[k++] = '0';
    snprintf(buf + k, sizeof buf - (size_t)k, "e%d", exp);
    return strtod(buf, NULL) == x;
}

/* True if x lies exactly halfway between two decimals of p significant
 * digits: its exact expansion has digit p+1 equal to 5 and nothing after. */
VERI_RT bool veri_exact_tie(double x, int p) {
    static char buf[1200];
    snprintf(buf, sizeof buf, "%.*e", 800, x);
    const char *s = buf + (buf[0] == '-' ? 1 : 0);
    int k = 0;
    for (; *s != '\0' && *s != 'e'; s++) {
        if (*s == '.') continue;
        if (k == p && *s != '5') return false;
        if (k > p && *s != '0') return false;
        k++;
    }
    return k > p;
}

/* Add delta (+1 or -1) to the last of n decimal digits, keeping n digits
 * and adjusting the exponent when the first digit carries or borrows. */
VERI_RT void veri_step_digits(char *digits, int n, int *exp, int delta) {
    int i = n - 1;
    if (delta > 0) {
        while (i >= 0 && digits[i] == '9') digits[i--] = '0';
        if (i >= 0) {
            digits[i]++;
        } else {
            digits[0] = '1';
            *exp += 1;
        }
    } else {
        while (i >= 0 && digits[i] == '0') digits[i--] = '9';
        if (i >= 0) digits[i]--;
        if (digits[0] == '0') {
            memmove(digits, digits + 1, (size_t)(n - 1));
            digits[n - 1] = '9';
            *exp -= 1;
        }
    }
}

/* The shortest decimal digits that read back as x, laid out for printing:
 * the same digits as Rust's `{}` for f64. For each length, the correctly
 * rounded decimal is tried first; if it does not read back, the decimal one
 * unit above or below may (the rounding interval of a power of two is
 * lopsided), and at most one of them can. */
VERI_RT void veri_fmt_f64(char *out, double x) {
    if (isnan(x)) {
        strcpy(out, "NaN");
        return;
    }
    if (isinf(x)) {
        strcpy(out, x > 0 ? "inf" : "-inf");
        return;
    }
    bool neg = signbit(x) != 0;
    char digits[32];
    int n = 0;
    int exp = 0;
    for (int p = 1; p <= 17; p++) {
        char buf[64];
        snprintf(buf, sizeof buf, "%.*e", p - 1, x);
        const char *s = buf + (buf[0] == '-' ? 1 : 0);
        n = 0;
        while (*s != '\0' && *s != 'e') {
            if (*s != '.') digits[n++] = *s;
            s++;
        }
        exp = *s == 'e' ? atoi(s + 1) : 0;
        if (veri_reads_back(neg, digits, n, exp, x)) {
            /* printf breaks an exact tie toward an even digit; Rust takes
             * the larger magnitude. */
            char up[32];
            int up_exp = exp;
            memcpy(up, digits, (size_t)n);
            veri_step_digits(up, n, &up_exp, 1);
            if (veri_reads_back(neg, up, n, up_exp, x) && veri_exact_tie(x, p)) {
                memcpy(digits, up, (size_t)n);
                exp = up_exp;
            }
            break;
        }
        if (x == 0.0) break;
        char up[32];
        int up_exp = exp;
        memcpy(up, digits, (size_t)n);
        veri_step_digits(up, n, &up_exp, 1);
        if (veri_reads_back(neg, up, n, up_exp, x)) {
            memcpy(digits, up, (size_t)n);
            exp = up_exp;
            break;
        }
        char down[32];
        int down_exp = exp;
        memcpy(down, digits, (size_t)n);
        veri_step_digits(down, n, &down_exp, -1);
        if (veri_reads_back(neg, down, n, down_exp, x)) {
            memcpy(digits, down, (size_t)n);
            exp = down_exp;
            break;
        }
    }
    while (n > 1 && digits[n - 1] == '0') n--;
    veri_layout_f64(out, neg, digits, n, exp);
}

typedef struct {
    char *ptr;
    int64_t len;
    int64_t cap;
} veri_sb;

VERI_RT void veri_sb_push(veri_sb *sb, const char *s, int64_t n) {
    if (sb->len + n > sb->cap) {
        int64_t cap = sb->cap * 2 + n + 16;
        char *p = veri_alloc(cap);
        if (sb->len > 0) memcpy(p, sb->ptr, (size_t)sb->len);
        sb->ptr = p;
        sb->cap = cap;
    }
    memcpy(sb->ptr + sb->len, s, (size_t)n);
    sb->len += n;
}

VERI_RT void veri_sb_str(veri_sb *sb, veri_str s) {
    veri_sb_push(sb, s.ptr, s.len);
}

VERI_RT void veri_sb_i64(veri_sb *sb, int64_t v) {
    char buf[32];
    int n = snprintf(buf, sizeof buf, "%" PRId64, v);
    veri_sb_push(sb, buf, n);
}

VERI_RT void veri_sb_f64(veri_sb *sb, double v) {
    char buf[64];
    veri_fmt_f64(buf, v);
    veri_sb_push(sb, buf, (int64_t)strlen(buf));
}

VERI_RT void veri_sb_bool(veri_sb *sb, bool v) {
    veri_sb_push(sb, v ? "true" : "false", v ? 4 : 5);
}

VERI_RT veri_str veri_sb_done(veri_sb *sb) {
    veri_str s = {sb->ptr != NULL ? sb->ptr : "", sb->len};
    return s;
}

VERI_RT veri_str veri_join(const veri_str *parts, int64_t n, veri_str sep) {
    veri_sb sb = {0};
    for (int64_t i = 0; i < n; i++) {
        if (i > 0) veri_sb_str(&sb, sep);
        veri_sb_str(&sb, parts[i]);
    }
    return veri_sb_done(&sb);
}

VERI_RT veri_unit veri_print_str(veri_str s) {
    fwrite(s.ptr, 1, (size_t)s.len, stdout);
    putchar('\n');
    return 0;
}

VERI_RT veri_unit veri_print_i64(int64_t v) {
    printf("%" PRId64 "\n", v);
    return 0;
}

VERI_RT veri_unit veri_print_f64(double v) {
    char buf[64];
    veri_fmt_f64(buf, v);
    printf("%s\n", buf);
    return 0;
}

VERI_RT veri_unit veri_print_bool(bool v) {
    printf("%s\n", v ? "true" : "false");
    return 0;
}
