
/* ---- TLS for servers: a certificate and its key (`veree_identity`), and
   the steps of agreeing on keys with a client. runtime_relay.c uses them. */

#if defined(__APPLE__) && !defined(VEREE_LIBSSL)
typedef struct {
    void *lib, *more;
    /* The certificate with its key, then the authorities between. */
    const void *chain;
} veree_identity;

/* The content of the DER value of type `tag` at `*at`, of `*n` bytes, and
   `*at` moved behind it; NULL if there is none. */
VEREE_RT const uint8_t *veree_der(const uint8_t **at, const uint8_t *end, int tag, size_t *n) {
    const uint8_t *p = *at;
    if (end - p < 2 || p[0] != tag) return NULL;
    size_t len = p[1], more = len > 0x80 ? len - 0x80 : 0;
    p += 2;
    if (len == 0x80 || more > 3 || (size_t)(end - p) < more) return NULL;
    if (more) len = 0;
    for (; more; more--) len = len << 8 | *p++;
    if ((size_t)(end - p) < len) return NULL;
    *n = len;
    *at = p + len;
    return p;
}

/* The key in `der`, PKCS#8, as the point and the number `SecKeyCreateWithData`
   takes, in `out`: its length, 0 if it is not a key of an elliptic curve.
   (`SecItemImport` reads every other kind.) */
VEREE_RT size_t veree_curve_key(const uint8_t *der, size_t len, uint8_t *out, size_t room) {
    static const uint8_t curve[] = {0x2a, 0x86, 0x48, 0xce, 0x3d, 2, 1};
    size_t n, k;
    const uint8_t *at = der, *p = veree_der(&at, der + len, 0x30, &n), *end = p + n;
    if (!p || !(at = p, veree_der(&at, end, 2, &k))) return 0;
    const uint8_t *kind = veree_der(&at, end, 0x30, &n), *inner = veree_der(&at, end, 4, &k);
    if (!kind || !inner) return 0;
    const uint8_t *name = veree_der(&kind, kind + n, 6, &n);
    if (!name || n != sizeof curve || memcmp(name, curve, n) != 0) return 0;
    at = inner;
    p = veree_der(&at, inner + k, 0x30, &n);
    if (!p || !(end = p + n, at = p, veree_der(&at, end, 2, &k))) return 0;
    const uint8_t *number = veree_der(&at, end, 4, &k);
    if (at < end && *at == 0xa0) veree_der(&at, end, 0xa0, &n);
    const uint8_t *open = veree_der(&at, end, 0xa1, &n);
    const uint8_t *point = open ? veree_der(&open, open + n, 3, &n) : NULL;
    if (!number || !point || n != 2 * k + 2 || point[0] != 0 || n - 1 + k > room) return 0;
    memcpy(out, point + 1, n - 1);
    memcpy(out + n - 1, number, k);
    return n - 1 + k;
}

/* The bytes that the PEM block after `p` holds, in `out`. */
VEREE_RT size_t veree_unpem(const char *p, const char *end, uint8_t *out, size_t room) {
    size_t n = 0;
    uint32_t bits = 0;
    int have = 0;
    while (p < end && *p != '\n') p++;
    for (; p < end && *p != '-'; p++) {
        char c = *p;
        int v = c >= 'A' && c <= 'Z' ? c - 'A' : c >= 'a' && c <= 'z' ? c - 'a' + 26
                : c >= '0' && c <= '9' ? c - '0' + 52 : c == '+' ? 62 : c == '/' ? 63 : -1;
        if (v < 0) continue;
        bits = bits << 6 | (uint32_t)v;
        have += 6;
        if (have < 8) continue;
        have -= 8;
        if (n == room) return 0;
        out[n++] = (uint8_t)(bits >> have);
    }
    return n;
}

/* What the PEM text `text` holds, or NULL. */
VEREE_RT const void *veree_st_items(veree_identity *id, veree_str text) {
    VEREE_FROM(id->more, const void *, CFDataCreate, const void *, const uint8_t *, long);
    VEREE_FROM(id->more, void, CFRelease, const void *);
    VEREE_FROM(id->more, long, CFArrayGetCount, const void *);
    VEREE_FROM(id->lib, int32_t, SecItemImport, const void *, const void *, void *, void *, uint32_t,
              const void *, void *, const void **);
    const void *data = text.len ? CFDataCreate(NULL, (const uint8_t *)text.ptr, (long)text.len) : NULL;
    const void *items = NULL;
    if (data && SecItemImport(data, NULL, NULL, NULL, 0, NULL, NULL, &items) != 0) items = NULL;
    if (data) CFRelease(data);
    if (items && CFArrayGetCount(items) == 0) {
        CFRelease(items);
        items = NULL;
    }
    return items;
}

/* The key in the PEM text `text`, or NULL; to be released. */
VEREE_RT const void *veree_st_key(veree_identity *id, veree_str text) {
    VEREE_FROM(id->more, const void *, CFDataCreate, const void *, const uint8_t *, long);
    VEREE_FROM(id->more, const void *, CFDictionaryCreate, const void *, const void **, const void **,
              long, const void *, const void *);
    VEREE_FROM(id->more, const void *, CFArrayGetValueAtIndex, const void *, long);
    VEREE_FROM(id->more, const void *, CFRetain, const void *);
    VEREE_FROM(id->more, void, CFRelease, const void *);
    VEREE_FROM(id->lib, const void *, SecKeyCreateWithData, const void *, const void *, const void **);
    /* A file may hold a certificate or a curve's name before the key. */
    const char *end = text.ptr + text.len, *p = NULL;
    for (int64_t i = 0; i + 16 <= text.len && !p; i++)
        if (memcmp(text.ptr + i, "PRIVATE KEY-----", 16) == 0) p = text.ptr + i;
    if (!p) return NULL;
    while (p > text.ptr && p[-1] != '\n') p--;
    uint8_t *der = veree_alloc(65536 + 256), *curve = der + 65536;
    size_t n = veree_curve_key(der, veree_unpem(p, end, der, 65536), curve, 256);
    if (n == 0) {
        veree_dispose(der);
        const void *items = veree_st_items(id, (veree_str){p, end - p, NULL});
        const void *key = items ? CFRetain(CFArrayGetValueAtIndex(items, 0)) : NULL;
        if (items) CFRelease(items);
        return key;
    }
    const void *names[2] = {*(const void **)dlsym(id->lib, "kSecAttrKeyType"),
                            *(const void **)dlsym(id->lib, "kSecAttrKeyClass")};
    const void *values[2] = {*(const void **)dlsym(id->lib, "kSecAttrKeyTypeECSECPrimeRandom"),
                             *(const void **)dlsym(id->lib, "kSecAttrKeyClassPrivate")};
    const void *about = CFDictionaryCreate(NULL, names, values, 2,
                                           dlsym(id->more, "kCFTypeDictionaryKeyCallBacks"),
                                           dlsym(id->more, "kCFTypeDictionaryValueCallBacks"));
    const void *data = CFDataCreate(NULL, curve, (long)n);
    veree_dispose(der);
    const void *key = SecKeyCreateWithData(data, about, NULL);
    CFRelease(data);
    CFRelease(about);
    return key;
}

/* Whether `key` is the key of the certificate `cert`. */
VEREE_RT bool veree_st_pair(veree_identity *id, const void *cert, const void *key) {
    VEREE_FROM(id->more, unsigned char, CFEqual, const void *, const void *);
    VEREE_FROM(id->more, unsigned long, CFGetTypeID, const void *);
    VEREE_FROM(id->more, void, CFRelease, const void *);
    VEREE_FROM(id->lib, unsigned long, SecCertificateGetTypeID, void);
    VEREE_FROM(id->lib, unsigned long, SecKeyGetTypeID, void);
    VEREE_FROM(id->lib, const void *, SecCertificateCopyKey, const void *);
    VEREE_FROM(id->lib, const void *, SecKeyCopyPublicKey, const void *);
    VEREE_FROM(id->lib, const void *, SecKeyCopyExternalRepresentation, const void *, const void **);
    if (CFGetTypeID(cert) != SecCertificateGetTypeID() || CFGetTypeID(key) != SecKeyGetTypeID()) return false;
    const void *both[2] = {SecCertificateCopyKey(cert), SecKeyCopyPublicKey(key)}, *bytes[2] = {NULL, NULL};
    for (int i = 0; i < 2; i++) {
        if (both[i]) bytes[i] = SecKeyCopyExternalRepresentation(both[i], NULL);
        if (both[i]) CFRelease(both[i]);
    }
    bool same = bytes[0] && bytes[1] && CFEqual(bytes[0], bytes[1]);
    for (int i = 0; i < 2; i++)
        if (bytes[i]) CFRelease(bytes[i]);
    return same;
}

/* The identity in two PEM texts: 0, or the error. */
VEREE_RT int veree_identity_make(veree_identity *id, veree_str cert, veree_str key) {
    static const char *const names[] = {
        "SecItemImport", "SecIdentityCreate", "SecKeyCreateWithData", "SecCertificateGetTypeID",
        "SecKeyGetTypeID", "SecCertificateCopyKey", "SecKeyCopyPublicKey",
        "SecKeyCopyExternalRepresentation", "SSLSetCertificate", "SSLCreateContext", "SSLSetIOFuncs",
        "SSLSetConnection", "SSLSetProtocolVersionMin", "SSLHandshake", "SSLRead", "SSLWrite", "SSLClose",
        "kSecAttrKeyType", "kSecAttrKeyClass", "kSecAttrKeyTypeECSECPrimeRandom",
        "kSecAttrKeyClassPrivate", NULL};
    static const char *const core[] = {
        "CFDataCreate", "CFDictionaryCreate", "CFArrayCreateMutable", "CFArrayAppendValue",
        "CFArrayGetCount", "CFArrayGetValueAtIndex", "CFRetain", "CFRelease", "CFEqual", "CFGetTypeID",
        "kCFTypeArrayCallBacks", "kCFTypeDictionaryKeyCallBacks", "kCFTypeDictionaryValueCallBacks", NULL};
    id->lib = dlopen("/System/Library/Frameworks/Security.framework/Security", RTLD_LAZY);
    id->more = dlopen("/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation", RTLD_LAZY);
    if (!id->lib || !id->more || !veree_has(id->lib, names) || !veree_has(id->more, core)) return VEREE_NO_TLS;
    VEREE_FROM(id->lib, const void *, SecIdentityCreate, const void *, const void *, const void *);
    VEREE_FROM(id->more, void *, CFArrayCreateMutable, const void *, long, const void *);
    VEREE_FROM(id->more, void, CFArrayAppendValue, void *, const void *);
    VEREE_FROM(id->more, long, CFArrayGetCount, const void *);
    VEREE_FROM(id->more, const void *, CFArrayGetValueAtIndex, const void *, long);
    VEREE_FROM(id->more, void, CFRelease, const void *);
    const void *certs = veree_st_items(id, cert), *own = certs ? veree_st_key(id, key) : NULL;
    const void *first = own ? CFArrayGetValueAtIndex(certs, 0) : NULL;
    const void *both = first && veree_st_pair(id, first, own) ? SecIdentityCreate(NULL, first, own) : NULL;
    if (both) {
        void *chain = CFArrayCreateMutable(NULL, 0, dlsym(id->more, "kCFTypeArrayCallBacks"));
        CFArrayAppendValue(chain, both);
        for (long i = 1; i < CFArrayGetCount(certs); i++)
            CFArrayAppendValue(chain, CFArrayGetValueAtIndex(certs, i));
        CFRelease(both);
        id->chain = chain;
    }
    if (own) CFRelease(own);
    if (certs) CFRelease(certs);
    return both ? 0 : VEREE_BAD_PAIR;
}

VEREE_RT void veree_identity_free(veree_identity *id) {
    if (id->chain) {
        VEREE_FROM(id->more, void, CFRelease, const void *);
        CFRelease(id->chain);
    }
}

/* Get ready to be the server of `t->fd`. */
VEREE_RT bool veree_tls_server(veree_tls *t, const veree_identity *id) {
    t->lib = dlopen("/System/Library/Frameworks/Security.framework/Security", RTLD_LAZY);
    t->more = dlopen("/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation", RTLD_LAZY);
    if (!t->lib || !t->more) return false;
    VEREE_FROM(t->lib, void *, SSLCreateContext, const void *, int32_t, int32_t);
    VEREE_FROM(t->lib, int32_t, SSLSetIOFuncs, void *, int32_t (*)(const void *, void *, size_t *),
              int32_t (*)(const void *, const void *, size_t *));
    VEREE_FROM(t->lib, int32_t, SSLSetConnection, void *, const void *);
    VEREE_FROM(t->lib, int32_t, SSLSetCertificate, void *, const void *);
    VEREE_FROM(t->lib, int32_t, SSLSetProtocolVersionMin, void *, int32_t);
    t->ssl = SSLCreateContext(NULL, 0, 0);
    return t->ssl && SSLSetIOFuncs(t->ssl, veree_st_read, veree_st_write) == 0
           && SSLSetConnection(t->ssl, t) == 0 && SSLSetCertificate(t->ssl, id->chain) == 0
           && SSLSetProtocolVersionMin(t->ssl, 8) == 0;
}

/* One step of agreeing on keys: 1 when done, 0 to wait, -1 to give up. */
VEREE_RT int veree_tls_accept(veree_tls *t) {
    VEREE_FROM(t->lib, int32_t, SSLHandshake, void *);
    int32_t rc = SSLHandshake(t->ssl);
    return rc == 0 ? 1 : rc == VEREE_ST_WAIT ? 0 : -1;
}
#else
typedef struct {
    void *lib, *ctx;
} veree_identity;

/* No key is asked for on the terminal: one with a password is refused. */
static __attribute__((unused)) int veree_no_password(char *buf, int size, int writing, void *with) {
    (void)buf, (void)size, (void)writing, (void)with;
    return 0;
}

/* The identity in two PEM texts: 0, or the error. */
VEREE_RT int veree_identity_make(veree_identity *id, veree_str cert, veree_str key) {
    static const char *const names[] = {
        "TLS_server_method", "SSL_CTX_new", "SSL_CTX_free", "SSL_CTX_ctrl", "SSL_CTX_set_options",
        "SSL_CTX_use_certificate", "SSL_CTX_use_PrivateKey", "SSL_CTX_check_private_key", "SSL_new",
        "SSL_free", "SSL_ctrl", "SSL_set_fd", "SSL_accept", "SSL_read", "SSL_write", "SSL_shutdown",
        "SSL_get_error", "BIO_new_mem_buf", "BIO_free", "PEM_read_bio_X509", "PEM_read_bio_PrivateKey",
        "X509_free", "EVP_PKEY_free", "ERR_clear_error", NULL};
    id->lib = veree_libssl();
    if (!id->lib || !veree_has(id->lib, names)) return VEREE_NO_TLS;
    VEREE_FROM(id->lib, const void *, TLS_server_method, void);
    VEREE_FROM(id->lib, void *, SSL_CTX_new, const void *);
    VEREE_FROM(id->lib, long, SSL_CTX_ctrl, void *, int, long, void *);
    VEREE_FROM(id->lib, uint64_t, SSL_CTX_set_options, void *, uint64_t);
    VEREE_FROM(id->lib, int, SSL_CTX_use_certificate, void *, void *);
    VEREE_FROM(id->lib, int, SSL_CTX_use_PrivateKey, void *, void *);
    VEREE_FROM(id->lib, int, SSL_CTX_check_private_key, const void *);
    VEREE_FROM(id->lib, void *, BIO_new_mem_buf, const void *, int);
    VEREE_FROM(id->lib, int, BIO_free, void *);
    VEREE_FROM(id->lib, void *, PEM_read_bio_X509, void *, void **, void *, void *);
    VEREE_FROM(id->lib, void *, PEM_read_bio_PrivateKey, void *, void **,
              int (*)(char *, int, int, void *), void *);
    VEREE_FROM(id->lib, void, X509_free, void *);
    VEREE_FROM(id->lib, void, EVP_PKEY_free, void *);
    VEREE_FROM(id->lib, void, ERR_clear_error, void);
    id->ctx = SSL_CTX_new(TLS_server_method());
    /* At least TLS 1.2 (control 123). */
    if (!id->ctx || SSL_CTX_ctrl(id->ctx, 123, 0x0303, NULL) != 1) return VEREE_NO_TLS;
    /* An end without notice is an end (OpenSSL 3 only). */
    SSL_CTX_set_options(id->ctx, 0x80);
    if (cert.len == 0 || key.len == 0 || cert.len > 1 << 24 || key.len > 1 << 24) return VEREE_BAD_PAIR;
    void *from = BIO_new_mem_buf(cert.ptr, (int)cert.len);
    void *one = PEM_read_bio_X509(from, NULL, NULL, NULL);
    bool good = one && SSL_CTX_use_certificate(id->ctx, one) == 1;
    if (one) X509_free(one);
    /* The authorities between are added (control 14), which keeps them. */
    while (good && (one = PEM_read_bio_X509(from, NULL, NULL, NULL)))
        good = SSL_CTX_ctrl(id->ctx, 14, 0, one) == 1;
    BIO_free(from);
    from = BIO_new_mem_buf(key.ptr, (int)key.len);
    void *own = good ? PEM_read_bio_PrivateKey(from, NULL, veree_no_password, NULL) : NULL;
    good = own && SSL_CTX_use_PrivateKey(id->ctx, own) == 1 && SSL_CTX_check_private_key(id->ctx) == 1;
    if (own) EVP_PKEY_free(own);
    BIO_free(from);
    ERR_clear_error();
    return good ? 0 : VEREE_BAD_PAIR;
}

VEREE_RT void veree_identity_free(veree_identity *id) {
    if (id->ctx) {
        VEREE_FROM(id->lib, void, SSL_CTX_free, void *);
        SSL_CTX_free(id->ctx);
    }
}

/* Get ready to be the server of `t->fd`. */
VEREE_RT bool veree_tls_server(veree_tls *t, const veree_identity *id) {
    t->lib = id->lib;
    VEREE_FROM(t->lib, void *, SSL_new, void *);
    VEREE_FROM(t->lib, long, SSL_ctrl, void *, int, long, void *);
    VEREE_FROM(t->lib, int, SSL_set_fd, void *, int);
    t->ssl = SSL_new(id->ctx);
    if (!t->ssl || SSL_set_fd(t->ssl, t->fd) != 1) return false;
    /* Partial writes, from a buffer that may move (control 33). */
    SSL_ctrl(t->ssl, 33, 3, NULL);
    return true;
}

/* One step of agreeing on keys: 1 when done, 0 to wait, -1 to give up. */
VEREE_RT int veree_tls_accept(veree_tls *t) {
    VEREE_FROM(t->lib, int, SSL_accept, void *);
    VEREE_FROM(t->lib, void, ERR_clear_error, void);
    ERR_clear_error();
    int rc = SSL_accept(t->ssl);
    return rc == 1 ? 1 : veree_tls_state(t, rc) == 0 ? 0 : -1;
}
#endif
