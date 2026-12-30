
/* ---- Floats as text, the string builder and printing: the shortest
   decimal that reads back, as the interpreter prints it. ---- */

/* Lay out decimal digits whose first digit has decimal exponent `exp`,
 * the same way as the interpreter's format_f64. */
VEREE_RT void veree_layout_f64(char *out, bool neg, const char *digits, int n, int exp) {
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
VEREE_RT bool veree_reads_back(bool neg, const char *digits, int n, int exp, double x) {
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
VEREE_RT bool veree_exact_tie(double x, int p) {
    char buf[1200];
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
VEREE_RT void veree_step_digits(char *digits, int n, int *exp, int delta) {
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
VEREE_RT void veree_fmt_f64(char *out, double x) {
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
        if (veree_reads_back(neg, digits, n, exp, x)) {
            /* printf breaks an exact tie toward an even digit; Rust takes
             * the larger magnitude. */
            char up[32];
            int up_exp = exp;
            memcpy(up, digits, (size_t)n);
            veree_step_digits(up, n, &up_exp, 1);
            if (veree_reads_back(neg, up, n, up_exp, x) && veree_exact_tie(x, p)) {
                memcpy(digits, up, (size_t)n);
                exp = up_exp;
            }
            break;
        }
        if (x == 0.0) break;
        char up[32];
        int up_exp = exp;
        memcpy(up, digits, (size_t)n);
        veree_step_digits(up, n, &up_exp, 1);
        if (veree_reads_back(neg, up, n, up_exp, x)) {
            memcpy(digits, up, (size_t)n);
            exp = up_exp;
            break;
        }
        char down[32];
        int down_exp = exp;
        memcpy(down, digits, (size_t)n);
        veree_step_digits(down, n, &down_exp, -1);
        if (veree_reads_back(neg, down, n, down_exp, x)) {
            memcpy(digits, down, (size_t)n);
            exp = down_exp;
            break;
        }
    }
    while (n > 1 && digits[n - 1] == '0') n--;
    veree_layout_f64(out, neg, digits, n, exp);
}

/* A string being built, in a buffer that starts with its count. */
typedef struct {
    int64_t *owner;
    int64_t len;
    int64_t cap;
} veree_sb;

VEREE_RT char *veree_sb_bytes(const veree_sb *sb) { return (char *)(sb->owner + 1); }

VEREE_RT void veree_sb_push(veree_sb *sb, const char *s, int64_t n) {
    /* Without a buffer there is no address to copy nothing to. */
    if (n == 0) return;
    if (sb->len + n > sb->cap) {
        sb->cap = sb->cap * 2 + n + 16;
        sb->owner = veree_realloc(sb->owner, (int64_t)sizeof(int64_t) + sb->cap);
    }
    memcpy(veree_sb_bytes(sb) + sb->len, s, (size_t)n);
    sb->len += n;
}

VEREE_RT void veree_sb_str(veree_sb *sb, veree_str s) {
    veree_sb_push(sb, s.ptr, s.len);
}

/* The digits from the last one back: `snprintf` takes several times as long. */
VEREE_RT void veree_sb_i64(veree_sb *sb, int64_t v) {
    char buf[20];
    int at = sizeof buf;
    uint64_t left = v < 0 ? 0 - (uint64_t)v : (uint64_t)v;
    do {
        buf[--at] = (char)('0' + left % 10);
        left /= 10;
    } while (left > 0);
    if (v < 0) buf[--at] = '-';
    veree_sb_push(sb, buf + at, (int64_t)sizeof buf - at);
}

VEREE_RT void veree_sb_f64(veree_sb *sb, double v) {
    char buf[64];
    veree_fmt_f64(buf, v);
    veree_sb_push(sb, buf, (int64_t)strlen(buf));
}

VEREE_RT void veree_sb_bool(veree_sb *sb, bool v) {
    veree_sb_push(sb, v ? "true" : "false", v ? 4 : 5);
}

/* The string built, held by the pool. */
VEREE_RT veree_str veree_sb_done(veree_sb *sb) {
    if (sb->owner == NULL) return (veree_str){"", 0, NULL};
    *sb->owner = 1;
    veree_str s = {veree_sb_bytes(sb), sb->len, sb->owner};
    vkeep_str(s, VEREE_GIVE);
    return s;
}

VEREE_RT veree_str veree_join(const veree_str *parts, int64_t n, veree_str sep) {
    veree_sb sb = {0};
    for (int64_t i = 0; i < n; i++) {
        if (i > 0) veree_sb_str(&sb, sep);
        veree_sb_str(&sb, parts[i]);
    }
    return veree_sb_done(&sb);
}

VEREE_RT veree_unit veree_print_str(veree_str s) {
    VEREE_LOCK();
    fwrite(s.ptr, 1, (size_t)s.len, stdout);
    putchar('\n');
    VEREE_UNLOCK();
    return 0;
}

VEREE_RT veree_unit veree_print_i64(int64_t v) {
    VEREE_LOCK();
    printf("%" PRId64 "\n", v);
    VEREE_UNLOCK();
    return 0;
}

VEREE_RT veree_unit veree_print_f64(double v) {
    char buf[64];
    veree_fmt_f64(buf, v);
    VEREE_LOCK();
    printf("%s\n", buf);
    VEREE_UNLOCK();
    return 0;
}

VEREE_RT veree_unit veree_print_bool(bool v) {
    VEREE_LOCK();
    printf("%s\n", v ? "true" : "false");
    VEREE_UNLOCK();
    return 0;
}
