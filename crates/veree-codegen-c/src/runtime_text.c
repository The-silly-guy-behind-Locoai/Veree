
/* ---- Input, and text from outside (veree-ast tast/text.rs) ---- */

/* The next line of input without its end (\n or \r\n); false at the end. */
/* The bytes of the UTF-8 character at `p` (`n` are left), or minus the
   bytes that start one but do not finish it (at least one). */
VEREE_RT int veree_utf8(const unsigned char *p, int64_t n) {
    unsigned char a = p[0], lo = 0x80, hi = 0xBF;
    if (a < 0x80) return 1;
    int size = a >= 0xC2 && a <= 0xDF ? 2 : (a & 0xF0) == 0xE0 ? 3 : a >= 0xF0 && a <= 0xF4 ? 4 : 0;
    if (size == 0) return -1;
    if (a == 0xE0) lo = 0xA0;
    if (a == 0xED) hi = 0x9F;
    if (a == 0xF0) lo = 0x90;
    if (a == 0xF4) hi = 0x8F;
    for (int i = 1; i < size; i++) {
        if (i >= n || p[i] < lo || p[i] > hi) return -i;
        lo = 0x80;
        hi = 0xBF;
    }
    return size;
}

/* What the builder holds, as text from outside: every sequence of bytes
   that is no character becomes U+FFFD, as in the interpreter. */
VEREE_RT veree_str veree_sb_text(veree_sb *sb) {
    if (sb->owner == NULL) return veree_sb_done(sb);
    const char *p = veree_sb_bytes(sb);
    int64_t n = sb->len, i = 0;
    while (i < n) {
        int k = veree_utf8((const unsigned char *)p + i, n - i);
        if (k < 0) break;
        i += k;
    }
    if (i == n) return veree_sb_done(sb);
    veree_sb out = {0};
    veree_sb_push(&out, p, i);
    while (i < n) {
        int k = veree_utf8((const unsigned char *)p + i, n - i);
        if (k > 0) veree_sb_push(&out, p + i, k);
        else veree_sb_push(&out, "\xEF\xBF\xBD", 3);
        i += k > 0 ? k : -k;
    }
    veree_dispose(sb->owner);
    return veree_sb_done(&out);
}

VEREE_RT bool veree_read_line(veree_str *out) {
    fflush(stdout);
    veree_sb sb = {0};
    int c = EOF;
    bool any = false;
    while ((c = getchar()) != EOF) {
        any = true;
        if (c == '\n') break;
        char ch = (char)c;
        veree_sb_push(&sb, &ch, 1);
    }
    if (!any) return false;
    if (c == '\n' && sb.len > 0 && veree_sb_bytes(&sb)[sb.len - 1] == '\r') sb.len--;
    *out = veree_sb_text(&sb);
    return true;
}

VEREE_RT veree_str veree_escape_html(veree_str s) {
    veree_sb sb = {0};
    for (int64_t i = 0; i < s.len; i++) {
        switch (s.ptr[i]) {
        case '&': veree_sb_push(&sb, "&amp;", 5); break;
        case '<': veree_sb_push(&sb, "&lt;", 4); break;
        case '>': veree_sb_push(&sb, "&gt;", 4); break;
        case '"': veree_sb_push(&sb, "&quot;", 6); break;
        case '\'': veree_sb_push(&sb, "&#39;", 5); break;
        default: veree_sb_push(&sb, s.ptr + i, 1);
        }
    }
    return veree_sb_done(&sb);
}

/* s in single quotes, each quote inside written as `with`. */
VEREE_RT veree_str veree_quote(veree_str s, const char *with, int64_t n) {
    veree_sb sb = {0};
    veree_sb_push(&sb, "'", 1);
    for (int64_t i = 0; i < s.len; i++) {
        if (s.ptr[i] == '\'') veree_sb_push(&sb, with, n);
        else veree_sb_push(&sb, s.ptr + i, 1);
    }
    veree_sb_push(&sb, "'", 1);
    return veree_sb_done(&sb);
}

/* The text with bytes `xs`, if they are valid UTF-8. */
VEREE_RT bool veree_from_bytes(const int64_t *xs, int64_t n, veree_str *out) {
    veree_sb sb = {0};
    bool ok = true;
    for (int64_t i = 0; i < n && ok; i++) {
        ok = xs[i] >= 0 && xs[i] <= 255;
        char c = (char)(unsigned char)(xs[i] & 255);
        veree_sb_push(&sb, &c, 1);
    }
    /* Held by the pool, so given back if it is no text. */
    veree_str s = veree_sb_done(&sb);
    for (int64_t i = 0; i < n && ok;) {
        int size = veree_utf8((const unsigned char *)s.ptr + i, n - i);
        ok = size > 0;
        i += size;
    }
    *out = s;
    return ok;
}

VEREE_RT bool veree_check_path(veree_str s) {
    if (s.len == 0 || s.ptr[0] == '/') return false;
    int64_t start = 0;
    for (int64_t i = 0; i <= s.len; i++) {
        if (i < s.len && (s.ptr[i] == '\\' || s.ptr[i] == '\0')) return false;
        if (i == s.len || s.ptr[i] == '/') {
            int64_t n = i - start;
            if (n == 0) return false;
            if (n == 1 && s.ptr[start] == '.') return false;
            if (n == 2 && s.ptr[start] == '.' && s.ptr[start + 1] == '.') return false;
            start = i + 1;
        }
    }
    return true;
}

VEREE_RT bool veree_parse_i64(veree_str s, int64_t *out) {
    int64_t i = 0;
    bool neg = s.len > 0 && s.ptr[0] == '-';
    if (neg) i = 1;
    if (i == s.len) return false;
    uint64_t limit = neg ? (uint64_t)INT64_MAX + 1 : (uint64_t)INT64_MAX;
    uint64_t v = 0;
    for (; i < s.len; i++) {
        char c = s.ptr[i];
        if (c < '0' || c > '9') return false;
        uint64_t d = (uint64_t)(c - '0');
        if (v > (limit - d) / 10) return false;
        v = v * 10 + d;
    }
    if (neg) *out = v == (uint64_t)INT64_MAX + 1 ? INT64_MIN : -(int64_t)v;
    else *out = (int64_t)v;
    return true;
}
