
/* ---- Servers (veri-ast tast/system.rs): ports, connections and whole
   HTTP requests. */
/* A connection: one that is sending its request, or, once that is whole,
   one the program has to answer. */
typedef struct veri_conn {
    int64_t id;
    int fd;
    /* With TLS, `fd` leads to the relay that talks to the client. */
    veri_relay *relay;
    veri_sb got;
    int64_t until;
    struct veri_conn *next;
} veri_conn;

/* A port the program listens on, and the connections it has taken that
   are still sending, at most VERI_COMING_MAX. */
typedef struct veri_port {
    int64_t id;
    int fd;
    /* The certificate and key, for TLS. */
    veri_identity *identity;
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

/* Listen on `address`, with the certificate and key `pair` if it is not
   NULL; the number of the port opened. */
VERI_RT bool veri_listen(veri_str address, const veri_str *pair, int64_t *id, veri_str *err) {
    char *port, *host = veri_address(address, &port);
    if (host == NULL) {
        *err = veri_failure("listen on", address, VERI_NO_ADDRESS);
        return false;
    }
    veri_identity *identity = NULL;
    if (pair) {
        identity = veri_alloc((int64_t)sizeof *identity);
        *identity = (veri_identity){0};
        int no = veri_identity_make(identity, pair[0], pair[1]);
        if (no) {
            veri_identity_free(identity);
            veri_dispose(identity);
            veri_dispose(host);
            *err = veri_failure("listen on", address, no);
            return false;
        }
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
        if (identity) veri_identity_free(identity);
        veri_dispose(identity);
        *err = veri_failure("listen on", address, bad);
        return false;
    }
    veri_port *made = veri_alloc((int64_t)sizeof *made);
    *made = (veri_port){0, fd, identity, PTHREAD_MUTEX_INITIALIZER, NULL, 0, NULL};
    VERI_LOCK();
    made->id = *id = ++veri_port_count;
    made->next = veri_ports;
    veri_ports = made;
    VERI_UNLOCK();
    return true;
}

/* `open_port(address)`. */
VERI_RT bool veri_open_port(veri_str address, int64_t *id, veri_str *err) {
    return veri_listen(address, NULL, id, err);
}

/* `open_port_tls(address, certificate, key)`. */
VERI_RT bool veri_open_port_tls(veri_str address, veri_str cert, veri_str key, int64_t *id, veri_str *err) {
    veri_str pair[2] = {cert, key};
    return veri_listen(address, pair, id, err);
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
    if (c->relay) veri_relay_leave(c->relay);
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
        veri_relay *relay = NULL;
        if (port->identity) fd = veri_relay_start(fd, port->identity, &relay);
        if (fd < 0) continue;
        veri_conn *c = veri_alloc((int64_t)sizeof *c), **end = &port->coming;
        *c = (veri_conn){0, fd, relay, {0}, veri_millis() + 30000, NULL};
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
        if (c->relay && bad == 0) bad = veri_relay_end(c->fd, c->relay);
        veri_close_conn(c);
    }
    if (bad) *err = veri_failure_at("reply to", id, bad);
    return bad == 0;
}
