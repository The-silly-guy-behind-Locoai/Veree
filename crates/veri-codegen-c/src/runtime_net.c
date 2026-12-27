
/* ---- The network (veri-ast tast/system.rs): `exchange` and
   `exchange_tls` as a client, and the four functions of a server. */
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

/* A connection: one that is sending its request, or, once that is whole,
   one the program has to answer. */
typedef struct veri_conn {
    int64_t id;
    int fd;
    veri_sb got;
    int64_t until;
    struct veri_conn *next;
} veri_conn;

/* A port the program listens on, and the connections it has taken that
   are still sending, at most VERI_COMING_MAX. */
typedef struct veri_port {
    int64_t id;
    int fd;
    pthread_mutex_t turn;
    veri_conn *coming;
    int count;
    struct veri_port *next;
} veri_port;

#define VERI_COMING_MAX 64
#define VERI_HEAD_MAX 65536
#define VERI_BODY_MAX 16777216
#define VERI_REFUSAL "HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"

VERI_STATE(veri_port *, veri_ports, NULL);
VERI_STATE(veri_conn *, veri_conns, NULL);
VERI_STATE(int64_t, veri_port_count, 0);
VERI_STATE(int64_t, veri_conn_count, 0);

VERI_RT int64_t veri_millis(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (int64_t)t.tv_sec * 1000 + t.tv_nsec / 1000000;
}

VERI_RT bool veri_named(const char *p, int64_t n, const char *name) {
    if (n != (int64_t)strlen(name)) return false;
    for (int64_t i = 0; i < n; i++) {
        char c = p[i] >= 'A' && p[i] <= 'Z' ? (char)(p[i] + 32) : p[i];
        if (c != name[i]) return false;
    }
    return true;
}

/* The length of the HTTP request that starts at `p`, of which `n` bytes
   are here: 0 until its head is whole, -1 if it is refused. The rules are
   those of `request_len` (veri-ast tast/system.rs). */
VERI_RT int64_t veri_request_len(const char *p, int64_t n) {
    int64_t line = 0, length = -1;
    for (int64_t i = 1; i < n && i < VERI_HEAD_MAX; i++) {
        if (p[i] != '\n' || p[i - 1] != '\r') continue;
        int64_t end = i - 1;
        if (end == line) return i + 1 + (length < 0 ? 0 : length);
        int64_t colon = line;
        while (colon < end && p[colon] != ':') colon++;
        if (line > 0 && veri_named(p + line, colon - line, "transfer-encoding")) return -1;
        if (line > 0 && veri_named(p + line, colon - line, "content-length")) {
            int64_t from = colon + 1, to = end, v = 0;
            while (from < to && (p[from] == ' ' || p[from] == '\t')) from++;
            while (to > from && (p[to - 1] == ' ' || p[to - 1] == '\t')) to--;
            if (length >= 0 || to <= from || to - from > 8) return -1;
            for (; from < to; from++) {
                if (p[from] < '0' || p[from] > '9') return -1;
                v = v * 10 + (p[from] - '0');
            }
            if (v > VERI_BODY_MAX) return -1;
            length = v;
        }
        line = i + 1;
    }
    return n >= VERI_HEAD_MAX ? -1 : 0;
}

/* `open_port(address)`: listen there; the number of the port opened. */
VERI_RT bool veri_open_port(veri_str address, int64_t *id, veri_str *err) {
    char *port, *host = veri_address(address, &port);
    if (host == NULL) {
        *err = veri_failure("listen on", address, VERI_NO_ADDRESS);
        return false;
    }
    struct addrinfo hints = {0}, *found = NULL;
    hints.ai_socktype = SOCK_STREAM;
    hints.ai_flags = AI_PASSIVE;
    int fd = -1, bad = getaddrinfo(host, port, &hints, &found) == 0 ? 0 : ENOENT;
    veri_dispose(host);
    for (struct addrinfo *a = bad ? NULL : found; a && fd < 0; a = a->ai_next) {
        int on = 1, s = socket(a->ai_family, a->ai_socktype, a->ai_protocol);
        if (s >= 0) {
            veri_socket_setup(s);
            setsockopt(s, SOL_SOCKET, SO_REUSEADDR, &on, sizeof on);
            if (bind(s, a->ai_addr, a->ai_addrlen) == 0 && listen(s, 128) == 0) fd = s;
        }
        bad = fd < 0 ? errno : 0;
        if (fd < 0 && s >= 0) close(s);
    }
    if (found) freeaddrinfo(found);
    if (bad) {
        *err = veri_failure("listen on", address, bad);
        return false;
    }
    veri_port *made = veri_alloc((int64_t)sizeof *made);
    *made = (veri_port){0, fd, PTHREAD_MUTEX_INITIALIZER, NULL, 0, NULL};
    VERI_LOCK();
    made->id = *id = ++veri_port_count;
    made->next = veri_ports;
    veri_ports = made;
    VERI_UNLOCK();
    return true;
}

/* A failure about the port or connection numbered `id`. */
VERI_RT veri_str veri_failure_at(const char *verb, int64_t id, int bad) {
    char buf[32];
    int n = snprintf(buf, sizeof buf, "%" PRId64, id);
    return veri_failure(verb, (veri_str){buf, n, NULL}, bad);
}

/* Take what `c` has sent: 1 once its request is whole, 0 while it is not,
   -1 when the connection is to be closed. */
VERI_RT int veri_take_request(veri_conn *c) {
    char buf[16384];
    for (;;) {
        ssize_t r = read(c->fd, buf, sizeof buf);
        if (r < 0 && errno == EINTR) continue;
        if (r < 0 && errno == EAGAIN) return veri_millis() < c->until ? 0 : -1;
        if (r <= 0) return -1;
        veri_sb_push(&c->got, buf, r);
        int64_t len = veri_request_len(veri_sb_bytes(&c->got), c->got.len);
        if (len < 0) {
            sigset_t old;
            veri_quiet(&old);
            ssize_t w = write(c->fd, VERI_REFUSAL, sizeof VERI_REFUSAL - 1);
            veri_unquiet(&old);
            (void)w;
            shutdown(c->fd, SHUT_WR);
            return -1;
        }
        if (len > 0 && c->got.len >= len) {
            c->got.len = len;
            return 1;
        }
    }
}

VERI_RT void veri_close_conn(veri_conn *c) {
    /* Closed with something unread, the system would throw away what the
       other side has not read yet. */
    char buf[4096];
    for (int i = 0; i < 64 && read(c->fd, buf, sizeof buf) > 0; i++) {
    }
    close(c->fd);
    veri_dispose(c->got.owner);
    veri_dispose(c);
}

/* Wait until one connection of `port` has sent a whole request. */
VERI_RT veri_conn *veri_wait_request(veri_port *port, int *bad) {
    for (;;) {
        struct pollfd ready[VERI_COMING_MAX + 1];
        int64_t now = veri_millis(), wait = -1;
        nfds_t n = 0;
        for (veri_conn **at = &port->coming; *at;) {
            veri_conn *c = *at;
            int got = veri_take_request(c);
            if (got == 0) {
                ready[n++] = (struct pollfd){c->fd, POLLIN, 0};
                int64_t left = c->until > now ? c->until - now : 0;
                if (wait < 0 || left < wait) wait = left;
                at = &c->next;
                continue;
            }
            *at = c->next;
            port->count--;
            if (got == 1) return c;
            veri_close_conn(c);
        }
        if (port->count < VERI_COMING_MAX) ready[n++] = (struct pollfd){port->fd, POLLIN, 0};
        if (poll(ready, n, (int)wait) <= 0 || ready[n - 1].fd != port->fd || !ready[n - 1].revents) continue;
        int fd = accept(port->fd, NULL, NULL);
        if (fd < 0) {
            if (errno == EAGAIN || errno == EINTR || errno == ECONNABORTED) continue;
            *bad = errno;
            return NULL;
        }
        veri_socket_setup(fd);
        veri_conn *c = veri_alloc((int64_t)sizeof *c), **end = &port->coming;
        *c = (veri_conn){0, fd, {0}, veri_millis() + 30000, NULL};
        while (*end) end = &(*end)->next;
        *end = c;
        port->count++;
    }
}

/* `next_request(port)`: wait for a request; the number of its connection. */
VERI_RT bool veri_next_request(int64_t id, int64_t *conn, veri_str *err) {
    VERI_LOCK();
    veri_port *port = veri_ports;
    while (port && port->id != id) port = port->next;
    VERI_UNLOCK();
    int bad = VERI_NOT_OPEN;
    veri_conn *c = NULL;
    if (port) {
        fflush(stdout);
        pthread_mutex_lock(&port->turn);
        c = veri_wait_request(port, &bad);
        pthread_mutex_unlock(&port->turn);
    }
    if (c == NULL) {
        *err = veri_failure_at("take a request from", id, bad);
        return false;
    }
    VERI_LOCK();
    c->id = *conn = ++veri_conn_count;
    c->next = veri_conns;
    veri_conns = c;
    VERI_UNLOCK();
    return true;
}

/* `read_request(conn)`: the request's text, empty if it is answered. */
VERI_RT veri_str veri_read_request(int64_t id) {
    veri_sb sb = {0};
    VERI_LOCK();
    veri_conn *c = veri_conns;
    while (c && c->id != id) c = c->next;
    if (c) veri_sb_push(&sb, veri_sb_bytes(&c->got), c->got.len);
    VERI_UNLOCK();
    return veri_sb_text(&sb);
}

/* `send_reply(conn, text)`: answer, and close the connection. */
VERI_RT bool veri_send_reply(int64_t id, veri_str text, veri_str *err) {
    VERI_LOCK();
    veri_conn **at = &veri_conns;
    while (*at && (*at)->id != id) at = &(*at)->next;
    veri_conn *c = *at;
    if (c) *at = c->next;
    VERI_UNLOCK();
    int bad = c ? 0 : VERI_NOT_OPEN;
    if (c) {
        sigset_t old;
        veri_quiet(&old);
        for (int64_t sent = 0; bad == 0 && sent < text.len;) {
            ssize_t w = write(c->fd, text.ptr + sent, (size_t)(text.len - sent));
            if (w >= 0) sent += w;
            else if (errno == EAGAIN) bad = veri_ready(c->fd, POLLOUT) ? 0 : errno;
            else if (errno != EINTR) bad = errno;
        }
        veri_unquiet(&old);
        shutdown(c->fd, SHUT_WR);
        veri_close_conn(c);
    }
    if (bad) *err = veri_failure_at("reply to", id, bad);
    return bad == 0;
}
