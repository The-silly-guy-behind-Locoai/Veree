
/* ---- The network (veree-ast tast/system.rs): `exchange` and
   `exchange_tls`. Servers are in runtime_server.c. */
#include <netinet/in.h>
#include <time.h>

/* The address `HOST:PORT` as two C strings in one buffer, with `*port`
   where the second starts; NULL if it is not one. */
VEREE_RT char *veree_address(veree_str address, char **port) {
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
    char *host = veree_cstr(address);
    host[colon] = 0;
    *port = host + colon + 1;
    return host;
}

/* A socket whose calls do not wait, which other programs do not inherit
   and which sends no signal when the other side is gone. */
VEREE_RT void veree_socket_setup(int fd) {
    fcntl(fd, F_SETFD, FD_CLOEXEC);
    fcntl(fd, F_SETFL, fcntl(fd, F_GETFL) | O_NONBLOCK);
#ifdef SO_NOSIGPIPE
    int on = 1;
    setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &on, sizeof on);
#endif
}

/* Hold back the signal of a write to a side that is gone, on systems
   where a socket cannot be told to send none, and take it back. */
VEREE_RT void veree_quiet(sigset_t *old) {
#ifndef SO_NOSIGPIPE
    sigset_t s;
    sigemptyset(&s);
    sigaddset(&s, SIGPIPE);
    pthread_sigmask(SIG_BLOCK, &s, old);
#else
    (void)old;
#endif
}

VEREE_RT void veree_unquiet(const sigset_t *old) {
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
VEREE_RT int veree_connect(const struct addrinfo *a) {
    int fd = socket(a->ai_family, a->ai_socktype, a->ai_protocol);
    if (fd < 0) return -1;
    veree_socket_setup(fd);
    int bad = connect(fd, a->ai_addr, a->ai_addrlen) == 0 ? 0 : errno;
    if (bad == EINPROGRESS || bad == EINTR) {
        socklen_t n = sizeof bad;
        if (!veree_ready(fd, POLLOUT) || getsockopt(fd, SOL_SOCKET, SO_ERROR, &bad, &n) != 0) bad = errno;
    }
    if (bad == 0) return fd;
    close(fd);
    errno = bad;
    return -1;
}

/* Send `data` over `fd` (over `t`, if it is not NULL), and gather what
   comes back until the other side closes: 0, or the error. */
VEREE_RT int veree_talk(int fd, veree_tls *t, veree_str data, veree_sb *sb) {
    int64_t sent = 0;
    char buf[16384];
    for (;;) {
        bool moved = false;
        if (sent < data.len) {
            const char *p = data.ptr + sent;
            int64_t n = data.len - sent, w;
            if (t) {
                w = veree_tls_write(t, p, n);
            } else {
                w = write(fd, p, (size_t)n);
                if (w < 0) w = errno == EAGAIN || errno == EINTR ? 0 : -1;
            }
            moved = w > 0;
            sent = w < 0 ? data.len : sent + w;
        }
        int64_t r;
        if (t) {
            r = veree_tls_read(t, buf, sizeof buf);
        } else {
            r = read(fd, buf, sizeof buf);
            if (r < 0 && errno != EAGAIN && errno != EINTR) r = -2;
        }
        if (r == 0) return 0;
        if (r == -2) return errno;
        if (r > 0) veree_sb_push(sb, buf, r);
        else if (!moved && !veree_ready(fd, sent < data.len ? POLLIN | POLLOUT : POLLIN)) return errno;
    }
}

/* `exchange(address, data)` and `exchange_tls`: send `data` to
   `host:port` and take what comes back until the other side closes. */
VEREE_RT bool veree_reach(veree_str address, veree_str data, bool tls, veree_str *out) {
    char *port, *host = veree_address(address, &port);
    if (host == NULL) {
        *out = veree_failure("reach", address, VEREE_NO_ADDRESS);
        return false;
    }
    struct addrinfo hints = {0}, *found = NULL;
    hints.ai_socktype = SOCK_STREAM;
    int fd = -1, bad = getaddrinfo(host, port, &hints, &found) == 0 ? 0 : ENOENT;
    for (struct addrinfo *a = bad ? NULL : found; a && fd < 0; a = a->ai_next) {
        fd = veree_connect(a);
        bad = fd < 0 ? errno : 0;
    }
    if (found) freeaddrinfo(found);
    veree_sb sb = {0};
    if (bad == 0) {
        sigset_t old;
        veree_quiet(&old);
        if (tls) {
            veree_tls t = {0};
            t.fd = fd;
            bad = veree_tls_open(&t, host);
            if (bad == 0) bad = veree_talk(fd, &t, data, &sb);
            veree_tls_close(&t);
        } else {
            bad = veree_talk(fd, NULL, data, &sb);
        }
        veree_unquiet(&old);
    }
    veree_dispose(host);
    if (fd >= 0) close(fd);
    if (bad) {
        veree_dispose(sb.owner);
        *out = veree_failure("reach", address, bad);
        return false;
    }
    *out = veree_sb_text(&sb);
    return true;
}

VEREE_RT bool veree_exchange(veree_str address, veree_str data, veree_str *out) {
    return veree_reach(address, data, false, out);
}

VEREE_RT bool veree_exchange_tls(veree_str address, veree_str data, veree_str *out) {
    return veree_reach(address, data, true, out);
}

VEREE_RT int64_t veree_millis(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (int64_t)t.tv_sec * 1000 + t.tv_nsec / 1000000;
}
