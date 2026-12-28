
/* ---- The network (veri-ast tast/system.rs): `exchange` and
   `exchange_tls`. Servers are in runtime_server.c. */
#include <netinet/in.h>
#include <time.h>

/* The address `HOST:PORT` as two C strings in one buffer, with `*port`
   where the second starts; NULL if it is not one. */
VERI_RT char *veri_address(veri_str address, char **port) {
    int64_t colon = -1, number = 0;
    bool good = true;
    for (int64_t i = 0; good && i < address.len; i++) {
        char c = address.ptr[i];
        bool digit = c >= '0' && c <= '9';
        if (c == ':' && colon < 0) colon = i;
        else if (colon >= 0) good = digit && (number = number * 10 + (c - '0')) <= 65535;
        else good = digit || ((c | 32) >= 'a' && (c | 32) <= 'z') || c == '-' || c == '.' || c == '_';
    }
    if (!good || colon < 1 || number == 0 || address.len - colon > 6) return NULL;
    char *host = veri_cstr(address);
    host[colon] = 0;
    *port = host + colon + 1;
    return host;
}

/* A socket whose calls do not wait, which other programs do not inherit
   and which sends no signal when the other side is gone. */
VERI_RT void veri_socket_setup(int fd) {
    fcntl(fd, F_SETFD, FD_CLOEXEC);
    fcntl(fd, F_SETFL, fcntl(fd, F_GETFL) | O_NONBLOCK);
#ifdef SO_NOSIGPIPE
    int on = 1;
    setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &on, sizeof on);
#endif
}

/* Hold back the signal of a write to a side that is gone, on systems
   where a socket cannot be told to send none, and take it back. */
VERI_RT void veri_quiet(sigset_t *old) {
#ifndef SO_NOSIGPIPE
    sigset_t s;
    sigemptyset(&s);
    sigaddset(&s, SIGPIPE);
    pthread_sigmask(SIG_BLOCK, &s, old);
#else
    (void)old;
#endif
}

VERI_RT void veri_unquiet(const sigset_t *old) {
#ifndef SO_NOSIGPIPE
    sigset_t s;
    sigemptyset(&s);
    sigaddset(&s, SIGPIPE);
    struct timespec none = {0, 0};
    if (!sigismember(old, SIGPIPE)) {
        while (sigtimedwait(&s, NULL, &none) > 0) {
        }
    }
    pthread_sigmask(SIG_SETMASK, old, NULL);
#else
    (void)old;
#endif
}

/* A connection to one address, or -1 with `errno` set. */
VERI_RT int veri_connect(const struct addrinfo *a) {
    int fd = socket(a->ai_family, a->ai_socktype, a->ai_protocol);
    if (fd < 0) return -1;
    veri_socket_setup(fd);
    int bad = connect(fd, a->ai_addr, a->ai_addrlen) == 0 ? 0 : errno;
    if (bad == EINPROGRESS || bad == EINTR) {
        socklen_t n = sizeof bad;
        if (!veri_ready(fd, POLLOUT) || getsockopt(fd, SOL_SOCKET, SO_ERROR, &bad, &n) != 0) bad = errno;
    }
    if (bad == 0) return fd;
    close(fd);
    errno = bad;
    return -1;
}

/* Send `data` over `fd` (over `t`, if it is not NULL), and gather what
   comes back until the other side closes: 0, or the error. */
VERI_RT int veri_talk(int fd, veri_tls *t, veri_str data, veri_sb *sb) {
    int64_t sent = 0;
    char buf[16384];
    for (;;) {
        bool moved = false;
        if (sent < data.len) {
            const char *p = data.ptr + sent;
            int64_t n = data.len - sent, w;
            if (t) {
                w = veri_tls_write(t, p, n);
            } else {
                w = write(fd, p, (size_t)n);
                if (w < 0) w = errno == EAGAIN || errno == EINTR ? 0 : -1;
            }
            moved = w > 0;
            sent = w < 0 ? data.len : sent + w;
        }
        int64_t r;
        if (t) {
            r = veri_tls_read(t, buf, sizeof buf);
        } else {
            r = read(fd, buf, sizeof buf);
            if (r < 0 && errno != EAGAIN && errno != EINTR) r = -2;
        }
        if (r == 0) return 0;
        if (r == -2) return errno;
        if (r > 0) veri_sb_push(sb, buf, r);
        else if (!moved && !veri_ready(fd, sent < data.len ? POLLIN | POLLOUT : POLLIN)) return errno;
    }
}

/* `exchange(address, data)` and `exchange_tls`: send `data` to
   `host:port` and take what comes back until the other side closes. */
VERI_RT bool veri_reach(veri_str address, veri_str data, bool tls, veri_str *out) {
    char *port, *host = veri_address(address, &port);
    if (host == NULL) {
        *out = veri_failure("reach", address, VERI_NO_ADDRESS);
        return false;
    }
    struct addrinfo hints = {0}, *found = NULL;
    hints.ai_socktype = SOCK_STREAM;
    int fd = -1, bad = getaddrinfo(host, port, &hints, &found) == 0 ? 0 : ENOENT;
    for (struct addrinfo *a = bad ? NULL : found; a && fd < 0; a = a->ai_next) {
        fd = veri_connect(a);
        bad = fd < 0 ? errno : 0;
    }
    if (found) freeaddrinfo(found);
    veri_sb sb = {0};
    if (bad == 0) {
        sigset_t old;
        veri_quiet(&old);
        if (tls) {
            veri_tls t = {0};
            t.fd = fd;
            bad = veri_tls_open(&t, host);
            if (bad == 0) bad = veri_talk(fd, &t, data, &sb);
            veri_tls_close(&t);
        } else {
            bad = veri_talk(fd, NULL, data, &sb);
        }
        veri_unquiet(&old);
    }
    veri_dispose(host);
    if (fd >= 0) close(fd);
    if (bad) {
        veri_dispose(sb.owner);
        *out = veri_failure("reach", address, bad);
        return false;
    }
    *out = veri_sb_text(&sb);
    return true;
}

VERI_RT bool veri_exchange(veri_str address, veri_str data, veri_str *out) {
    return veri_reach(address, data, false, out);
}

VERI_RT bool veri_exchange_tls(veri_str address, veri_str data, veri_str *out) {
    return veri_reach(address, data, true, out);
}

VERI_RT int64_t veri_millis(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (int64_t)t.tv_sec * 1000 + t.tv_nsec / 1000000;
}
