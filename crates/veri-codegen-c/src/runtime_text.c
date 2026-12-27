
/* ---- Input, and text from outside (veri-ast tast/text.rs) ---- */

/* The next line of input without its end (\n or \r\n); false at the end. */
VERI_RT bool veri_read_line(veri_str *out) {
    fflush(stdout);
    veri_sb sb = {0};
    int c = EOF;
    bool any = false;
    while ((c = getchar()) != EOF) {
        any = true;
        if (c == '\n') break;
        char ch = (char)c;
        veri_sb_push(&sb, &ch, 1);
    }
    if (!any) return false;
    if (c == '\n' && sb.len > 0 && veri_sb_bytes(&sb)[sb.len - 1] == '\r') sb.len--;
    *out = veri_sb_done(&sb);
    return true;
}

VERI_RT veri_str veri_escape_html(veri_str s) {
    veri_sb sb = {0};
    for (int64_t i = 0; i < s.len; i++) {
        switch (s.ptr[i]) {
        case '&': veri_sb_push(&sb, "&amp;", 5); break;
        case '<': veri_sb_push(&sb, "&lt;", 4); break;
        case '>': veri_sb_push(&sb, "&gt;", 4); break;
        case '"': veri_sb_push(&sb, "&quot;", 6); break;
        case '\'': veri_sb_push(&sb, "&#39;", 5); break;
        default: veri_sb_push(&sb, s.ptr + i, 1);
        }
    }
    return veri_sb_done(&sb);
}

/* s in single quotes, each quote inside written as `with`. */
VERI_RT veri_str veri_quote(veri_str s, const char *with, int64_t n) {
    veri_sb sb = {0};
    veri_sb_push(&sb, "'", 1);
    for (int64_t i = 0; i < s.len; i++) {
        if (s.ptr[i] == '\'') veri_sb_push(&sb, with, n);
        else veri_sb_push(&sb, s.ptr + i, 1);
    }
    veri_sb_push(&sb, "'", 1);
    return veri_sb_done(&sb);
}

VERI_RT bool veri_check_path(veri_str s) {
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

VERI_RT bool veri_parse_i64(veri_str s, int64_t *out) {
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
