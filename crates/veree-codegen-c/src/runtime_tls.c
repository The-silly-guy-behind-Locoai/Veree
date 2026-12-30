
/* ---- TLS, by the system's own library, found when a program first
   needs it, so that no other program depends on one: Secure Transport on
   macOS, OpenSSL elsewhere. TLS 1.2 or later; the certificate must be
   valid, for this host, and signed by an authority the system trusts, or
   by one in the file SSL_CERT_FILE names, where that is set. */
#include <arpa/inet.h>
#include <dlfcn.h>
#include <poll.h>
#include <unistd.h>

typedef struct {
    int fd;
    /* What the library waits for: POLLIN or POLLOUT. */
    short wants;
    /* Bytes taken from the program that are not all sent. */
    size_t held;
    void *lib, *more, *ctx, *ssl;
} veree_tls;

/* Whether `fd` is ready for one of `events` within `ms` milliseconds; if
   not, `errno` says why. */
VEREE_RT short veree_ready_in(int fd, short events, int ms) {
    struct pollfd p = {fd, events, 0};
    int n;
    while ((n = poll(&p, 1, ms)) < 0 && errno == EINTR) {
    }
    if (n == 0) errno = ETIMEDOUT;
    return n > 0 ? p.revents : 0;
}

VEREE_RT short veree_ready(int fd, short events) { return veree_ready_in(fd, events, 30000); }

/* A function of a library: `VEREE_FROM(lib, int, SSL_connect, void *)`. */
#define VEREE_FROM(lib, ret, name, ...) \
    ret (*name)(__VA_ARGS__) = (ret(*)(__VA_ARGS__))dlsym(lib, #name)

VEREE_RT bool veree_has(void *lib, const char *const *names) {
    for (int i = 0; names[i]; i++)
        if (dlsym(lib, names[i]) == NULL) return false;
    return true;
}

#if defined(__APPLE__) && !defined(VEREE_LIBSSL)
#define VEREE_ST_WAIT (-9803)
#define VEREE_ST_CLOSED (-9805)
#define VEREE_ST_ABORTED (-9806)
#define VEREE_ST_NO_NOTIFY (-9816)
#define VEREE_ST_CERT (-9841)

static __attribute__((unused)) int32_t veree_st_read(const void *conn, void *data, size_t *n) {
    veree_tls *t = (veree_tls *)(uintptr_t)conn;
    size_t want = *n;
    *n = 0;
    while (*n < want) {
        ssize_t r = read(t->fd, (char *)data + *n, want - *n);
        if (r > 0) {
            *n += (size_t)r;
        } else if (r == 0) {
            return VEREE_ST_NO_NOTIFY;
        } else if (errno != EINTR) {
            t->wants = POLLIN;
            return errno == EAGAIN ? VEREE_ST_WAIT : VEREE_ST_ABORTED;
        }
    }
    return 0;
}

static __attribute__((unused)) int32_t veree_st_write(const void *conn, const void *data, size_t *n) {
    veree_tls *t = (veree_tls *)(uintptr_t)conn;
    size_t want = *n;
    *n = 0;
    while (*n < want) {
        ssize_t w = write(t->fd, (const char *)data + *n, want - *n);
        if (w > 0) {
            *n += (size_t)w;
        } else if (w < 0 && errno != EINTR) {
            t->wants = POLLOUT;
            return errno == EAGAIN ? VEREE_ST_WAIT : VEREE_ST_ABORTED;
        }
    }
    return 0;
}

/* The certificates in the file `path`, or NULL. */
VEREE_RT const void *veree_st_roots(veree_tls *t, const char *path) {
    VEREE_FROM(t->more, const void *, CFDataCreate, const void *, const uint8_t *, long);
    VEREE_FROM(t->more, void, CFRelease, const void *);
    VEREE_FROM(t->lib, int32_t, SecItemImport, const void *, const void *, void *, void *, uint32_t,
              const void *, void *, const void **);
    FILE *f = fopen(path, "rb");
    if (!f) return NULL;
    veree_sb sb = {0};
    char buf[4096];
    size_t n;
    while ((n = fread(buf, 1, sizeof buf, f)) > 0) veree_sb_push(&sb, buf, (int64_t)n);
    fclose(f);
    if (sb.len == 0) return NULL;
    const void *data = CFDataCreate(NULL, (const uint8_t *)veree_sb_bytes(&sb), (long)sb.len);
    veree_dispose(sb.owner);
    const void *items = NULL;
    if (data && SecItemImport(data, NULL, NULL, NULL, 0, NULL, NULL, &items) != 0) items = NULL;
    if (data) CFRelease(data);
    return items;
}

/* Whether the certificate the other side showed is one to trust. */
VEREE_RT bool veree_st_trusted(veree_tls *t, const char *host) {
    VEREE_FROM(t->more, const void *, CFStringCreateWithCString, const void *, const char *, uint32_t);
    VEREE_FROM(t->more, void, CFRelease, const void *);
    VEREE_FROM(t->lib, int32_t, SSLCopyPeerTrust, void *, void **);
    VEREE_FROM(t->lib, const void *, SecPolicyCreateSSL, unsigned char, const void *);
    VEREE_FROM(t->lib, int32_t, SecTrustSetPolicies, void *, const void *);
    VEREE_FROM(t->lib, int32_t, SecTrustSetAnchorCertificates, void *, const void *);
    VEREE_FROM(t->lib, int32_t, SecTrustSetAnchorCertificatesOnly, void *, unsigned char);
    VEREE_FROM(t->lib, bool, SecTrustEvaluateWithError, void *, const void **);
    void *trust = NULL;
    if (SSLCopyPeerTrust(t->ssl, &trust) != 0 || trust == NULL) return false;
    const void *name = CFStringCreateWithCString(NULL, host, 0x08000100);
    const void *policy = name ? SecPolicyCreateSSL(1, name) : NULL;
    bool good = policy && SecTrustSetPolicies(trust, policy) == 0;
    const char *file = getenv("SSL_CERT_FILE");
    if (good && file && *file) {
        const void *roots = veree_st_roots(t, file);
        good = roots && SecTrustSetAnchorCertificates(trust, roots) == 0
               && SecTrustSetAnchorCertificatesOnly(trust, 1) == 0;
        if (roots) CFRelease(roots);
    }
    good = good && SecTrustEvaluateWithError(trust, NULL);
    if (policy) CFRelease(policy);
    if (name) CFRelease(name);
    CFRelease(trust);
    return good;
}

VEREE_RT void veree_tls_close(veree_tls *t) {
    if (t->ssl) {
        VEREE_FROM(t->lib, int32_t, SSLClose, void *);
        VEREE_FROM(t->more, void, CFRelease, const void *);
        SSLClose(t->ssl);
        CFRelease(t->ssl);
    }
    if (t->lib) dlclose(t->lib);
    if (t->more) dlclose(t->more);
}

/* Agree on keys over `t->fd`, connected to `host`: 0, or the error. */
VEREE_RT int veree_tls_open(veree_tls *t, const char *host) {
    static const char *const names[] = {
        "SSLCreateContext", "SSLSetIOFuncs", "SSLSetConnection", "SSLSetPeerDomainName",
        "SSLSetSessionOption", "SSLSetProtocolVersionMin", "SSLHandshake", "SSLRead", "SSLWrite",
        "SSLClose", "SSLCopyPeerTrust", "SecPolicyCreateSSL", "SecTrustSetPolicies",
        "SecTrustSetAnchorCertificates", "SecTrustSetAnchorCertificatesOnly",
        "SecTrustEvaluateWithError", "SecItemImport", NULL};
    static const char *const core[] = {"CFDataCreate", "CFStringCreateWithCString", "CFRelease", NULL};
    t->lib = dlopen("/System/Library/Frameworks/Security.framework/Security", RTLD_LAZY);
    t->more = dlopen("/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation", RTLD_LAZY);
    if (!t->lib || !t->more || !veree_has(t->lib, names) || !veree_has(t->more, core)) return VEREE_NO_TLS;
    VEREE_FROM(t->lib, void *, SSLCreateContext, const void *, int32_t, int32_t);
    VEREE_FROM(t->lib, int32_t, SSLSetIOFuncs, void *, int32_t (*)(const void *, void *, size_t *),
              int32_t (*)(const void *, const void *, size_t *));
    VEREE_FROM(t->lib, int32_t, SSLSetConnection, void *, const void *);
    VEREE_FROM(t->lib, int32_t, SSLSetPeerDomainName, void *, const char *, size_t);
    VEREE_FROM(t->lib, int32_t, SSLSetSessionOption, void *, int32_t, unsigned char);
    VEREE_FROM(t->lib, int32_t, SSLSetProtocolVersionMin, void *, int32_t);
    VEREE_FROM(t->lib, int32_t, SSLHandshake, void *);
    t->ssl = SSLCreateContext(NULL, 1, 0);
    /* Option 0 stops the handshake at the certificate, for us to check. */
    if (!t->ssl || SSLSetIOFuncs(t->ssl, veree_st_read, veree_st_write) != 0
        || SSLSetConnection(t->ssl, t) != 0 || SSLSetPeerDomainName(t->ssl, host, strlen(host)) != 0
        || SSLSetSessionOption(t->ssl, 0, 1) != 0 || SSLSetProtocolVersionMin(t->ssl, 8) != 0)
        return VEREE_NO_TLS;
    bool trusted = false;
    int32_t rc;
    while ((rc = SSLHandshake(t->ssl)) != 0) {
        if (rc == VEREE_ST_WAIT) {
            if (!veree_ready(t->fd, t->wants)) return errno;
        } else if (rc != VEREE_ST_CERT || trusted) {
            return EPROTO;
        } else if (!(trusted = veree_st_trusted(t, host))) {
            return VEREE_BAD_CERT;
        }
    }
    return trusted ? 0 : VEREE_BAD_CERT;
}

/* Bytes taken, 0 when it must wait, -1 when the other side takes no more. */
VEREE_RT int64_t veree_tls_write(veree_tls *t, const char *p, int64_t n) {
    VEREE_FROM(t->lib, int32_t, SSLWrite, void *, const void *, size_t, size_t *);
    size_t done = 0, some = n > 16384 ? 16384 : (size_t)n;
    int32_t rc = t->held ? SSLWrite(t->ssl, NULL, 0, &done) : SSLWrite(t->ssl, p, some, &done);
    if (rc == VEREE_ST_WAIT) {
        if (!t->held) t->held = some;
        return 0;
    }
    if (rc != 0) return -1;
    if (t->held) done = t->held;
    t->held = 0;
    return (int64_t)done;
}

/* Bytes read, 0 at the end, -1 when it must wait, -2 on an error. */
VEREE_RT int64_t veree_tls_read(veree_tls *t, char *p, int64_t n) {
    VEREE_FROM(t->lib, int32_t, SSLRead, void *, void *, size_t, size_t *);
    size_t got = 0;
    int32_t rc = SSLRead(t->ssl, p, (size_t)n, &got);
    if (got > 0) return (int64_t)got;
    if (rc == 0 || rc == VEREE_ST_WAIT) return -1;
    if (rc == VEREE_ST_CLOSED || rc == VEREE_ST_NO_NOTIFY) return 0;
    errno = EPROTO;
    return -2;
}
#else
VEREE_RT void *veree_libssl(void) {
#ifdef VEREE_LIBSSL
    return dlopen(VEREE_LIBSSL, RTLD_LAZY);
#else
    void *lib = dlopen("libssl.so.3", RTLD_LAZY);
    if (!lib) lib = dlopen("libssl.so.1.1", RTLD_LAZY);
    return lib ? lib : dlopen("libssl.so", RTLD_LAZY);
#endif
}

VEREE_RT void veree_tls_close(veree_tls *t) {
    if (t->ssl) {
        VEREE_FROM(t->lib, int, SSL_shutdown, void *);
        VEREE_FROM(t->lib, void, SSL_free, void *);
        SSL_shutdown(t->ssl);
        SSL_free(t->ssl);
    }
    if (t->ctx) {
        VEREE_FROM(t->lib, void, SSL_CTX_free, void *);
        SSL_CTX_free(t->ctx);
    }
}

/* What an SSL call that gave `rc` came to: 0 to wait (`t->wants`), 1 at
   the end, 2 on an error. */
VEREE_RT int veree_tls_state(veree_tls *t, int rc) {
    VEREE_FROM(t->lib, int, SSL_get_error, const void *, int);
    int e = SSL_get_error(t->ssl, rc);
    if (e == 2 || e == 3) {
        t->wants = e == 2 ? POLLIN : POLLOUT;
        return 0;
    }
    /* A side that closes without saying so ends its text too. */
    return e == 6 || (e == 5 && rc == 0) ? 1 : 2;
}

/* Agree on keys over `t->fd`, connected to `host`: 0, or the error. The
   library stays loaded: it cleans up when the program ends. */
VEREE_RT int veree_tls_open(veree_tls *t, const char *host) {
    static const char *const names[] = {
        "TLS_client_method", "SSL_CTX_new", "SSL_CTX_free", "SSL_CTX_ctrl", "SSL_CTX_set_options",
        "SSL_CTX_set_default_verify_paths", "SSL_CTX_load_verify_locations", "SSL_CTX_set_verify",
        "SSL_new", "SSL_free", "SSL_ctrl", "SSL_set_fd", "SSL_set1_host", "SSL_get0_param",
        "SSL_connect", "SSL_read", "SSL_write", "SSL_shutdown", "SSL_get_error",
        "SSL_get_verify_result", "X509_VERIFY_PARAM_set1_ip_asc", "ERR_clear_error", NULL};
    t->lib = veree_libssl();
    if (!t->lib || !veree_has(t->lib, names)) return VEREE_NO_TLS;
    VEREE_FROM(t->lib, const void *, TLS_client_method, void);
    VEREE_FROM(t->lib, void *, SSL_CTX_new, const void *);
    VEREE_FROM(t->lib, long, SSL_CTX_ctrl, void *, int, long, void *);
    VEREE_FROM(t->lib, uint64_t, SSL_CTX_set_options, void *, uint64_t);
    VEREE_FROM(t->lib, int, SSL_CTX_set_default_verify_paths, void *);
    VEREE_FROM(t->lib, int, SSL_CTX_load_verify_locations, void *, const char *, const char *);
    VEREE_FROM(t->lib, void, SSL_CTX_set_verify, void *, int, void *);
    VEREE_FROM(t->lib, void *, SSL_new, void *);
    VEREE_FROM(t->lib, long, SSL_ctrl, void *, int, long, void *);
    VEREE_FROM(t->lib, int, SSL_set_fd, void *, int);
    VEREE_FROM(t->lib, int, SSL_set1_host, void *, const char *);
    VEREE_FROM(t->lib, void *, SSL_get0_param, void *);
    VEREE_FROM(t->lib, int, SSL_connect, void *);
    VEREE_FROM(t->lib, long, SSL_get_verify_result, const void *);
    VEREE_FROM(t->lib, int, X509_VERIFY_PARAM_set1_ip_asc, void *, const char *);
    VEREE_FROM(t->lib, void, ERR_clear_error, void);
    t->ctx = SSL_CTX_new(TLS_client_method());
    /* At least TLS 1.2 (control 123). */
    if (!t->ctx || SSL_CTX_ctrl(t->ctx, 123, 0x0303, NULL) != 1) return VEREE_NO_TLS;
    /* An end without notice is an end (OpenSSL 3 only). */
    SSL_CTX_set_options(t->ctx, 0x80);
    const char *file = getenv("SSL_CERT_FILE");
    int roots = file && *file ? SSL_CTX_load_verify_locations(t->ctx, file, NULL)
                              : SSL_CTX_set_default_verify_paths(t->ctx);
    if (roots != 1) return VEREE_BAD_CERT;
    SSL_CTX_set_verify(t->ctx, 1, NULL);
    t->ssl = SSL_new(t->ctx);
    if (!t->ssl || SSL_set_fd(t->ssl, t->fd) != 1) return VEREE_NO_TLS;
    /* Partial writes, from a buffer that may move (control 33). */
    SSL_ctrl(t->ssl, 33, 3, NULL);
    struct in_addr ip;
    if (inet_pton(AF_INET, host, &ip) == 1) {
        if (X509_VERIFY_PARAM_set1_ip_asc(SSL_get0_param(t->ssl), host) != 1) return VEREE_NO_TLS;
    } else if (SSL_set1_host(t->ssl, host) != 1 || SSL_ctrl(t->ssl, 55, 0, (void *)(uintptr_t)host) != 1) {
        /* Control 55 names the host to the server. */
        return VEREE_NO_TLS;
    }
    for (;;) {
        ERR_clear_error();
        int rc = SSL_connect(t->ssl);
        if (rc == 1) break;
        if (veree_tls_state(t, rc) != 0)
            return SSL_get_verify_result(t->ssl) != 0 ? VEREE_BAD_CERT : EPROTO;
        if (!veree_ready(t->fd, t->wants)) return errno;
    }
    return SSL_get_verify_result(t->ssl) == 0 ? 0 : VEREE_BAD_CERT;
}

/* Bytes taken, 0 when it must wait, -1 when the other side takes no more. */
VEREE_RT int64_t veree_tls_write(veree_tls *t, const char *p, int64_t n) {
    VEREE_FROM(t->lib, int, SSL_write, void *, const void *, int);
    VEREE_FROM(t->lib, void, ERR_clear_error, void);
    ERR_clear_error();
    int rc = SSL_write(t->ssl, p, n > 16384 ? 16384 : (int)n);
    if (rc > 0) return rc;
    return veree_tls_state(t, rc) == 0 ? 0 : -1;
}

/* Bytes read, 0 at the end, -1 when it must wait, -2 on an error. */
VEREE_RT int64_t veree_tls_read(veree_tls *t, char *p, int64_t n) {
    VEREE_FROM(t->lib, int, SSL_read, void *, void *, int);
    VEREE_FROM(t->lib, void, ERR_clear_error, void);
    ERR_clear_error();
    int rc = SSL_read(t->ssl, p, (int)n);
    if (rc > 0) return rc;
    int state = veree_tls_state(t, rc);
    if (state == 2) errno = EPROTO;
    return state == 0 ? -1 : state == 1 ? 0 : -2;
}
#endif
