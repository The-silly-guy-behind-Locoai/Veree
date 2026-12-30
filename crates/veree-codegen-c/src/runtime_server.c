
/* ---- Servers (veree-ast tast/system.rs): ports, connections and whole
   HTTP requests. */
/* A connection: one that is sending its request, or, once that is whole,
   one the program has to answer. */
typedef struct veree_conn {
    int64_t id;
    int fd;
    /* With TLS, `fd` leads to the relay that talks to the client. */
    veree_relay *relay;
    veree_sb got;
    int64_t until;
    struct veree_conn *next;
} veree_conn;

/* A port the program listens on, and the connections it has taken that
   are still sending, at most VEREE_COMING_MAX. */
typedef struct veree_port {
    int64_t id;
    int fd;
    /* The certificate and key, for TLS. */
    veree_identity *identity;
    pthread_mutex_t turn;
    veree_conn *coming;
    int count;
    struct veree_port *next;
} veree_port;

#define VEREE_COMING_MAX 64
#define VEREE_HEAD_MAX 65536
#define VEREE_BODY_MAX 16777216
#define VEREE_REFUSAL "HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"

VEREE_STATE(veree_port *, veree_ports, NULL);
VEREE_STATE(veree_conn *, veree_conns, NULL);
VEREE_STATE(int64_t, veree_port_count, 0);
VEREE_STATE(int64_t, veree_conn_count, 0);

VEREE_RT bool veree_named(const char *p, int64_t n, const char *name) {
    if (n != (int64_t)strlen(name)) return false;
    for (int64_t i = 0; i < n; i++) {
        char c = p[i] >= 'A' && p[i] <= 'Z' ? (char)(p[i] + 32) : p[i];
        if (c != name[i]) return false;
    }
    return true;
}

/* The length of the HTTP request that starts at `p`, of which `n` bytes
   are here: 0 until its head is whole, -1 if it is refused. The rules are
   those of `request_len` (veree-ast tast/system.rs). */
VEREE_RT int64_t veree_request_len(const char *p, int64_t n) {
    int64_t line = 0, length = -1;
    for (int64_t i = 1; i < n && i < VEREE_HEAD_MAX; i++) {
        if (p[i] != '\n' || p[i - 1] != '\r') continue;
        int64_t end = i - 1;
        if (end == line) return i + 1 + (length < 0 ? 0 : length);
        int64_t colon = line;
        while (colon < end && p[colon] != ':') colon++;
        if (line > 0 && veree_named(p + line, colon - line, "transfer-encoding")) return -1;
        if (line > 0 && veree_named(p + line, colon - line, "content-length")) {
            int64_t from = colon + 1, to = end, v = 0;
            while (from < to && (p[from] == ' ' || p[from] == '\t')) from++;
            while (to > from && (p[to - 1] == ' ' || p[to - 1] == '\t')) to--;
            if (length >= 0 || to <= from || to - from > 8) return -1;
            for (; from < to; from++) {
                if (p[from] < '0' || p[from] > '9') return -1;
                v = v * 10 + (p[from] - '0');
            }
            if (v > VEREE_BODY_MAX) return -1;
            length = v;
        }
        line = i + 1;
    }
    return n >= VEREE_HEAD_MAX ? -1 : 0;
}

/* Listen on `address`, with the certificate and key `pair` if it is not
   NULL; the number of the port opened. */
VEREE_RT bool veree_listen(veree_str address, const veree_str *pair, int64_t *id, veree_str *err) {
    char *port, *host = veree_address(address, &port);
    if (host == NULL) {
        *err = veree_failure("listen on", address, VEREE_NO_ADDRESS);
        return false;
    }
    veree_identity *identity = NULL;
    if (pair) {
        identity = veree_alloc((int64_t)sizeof *identity);
        *identity = (veree_identity){0};
        int no = veree_identity_make(identity, pair[0], pair[1]);
        if (no) {
            veree_identity_free(identity);
            veree_dispose(identity);
            veree_dispose(host);
            *err = veree_failure("listen on", address, no);
            return false;
        }
    }
    struct addrinfo hints = {0}, *found = NULL;
    hints.ai_socktype = SOCK_STREAM;
    hints.ai_flags = AI_PASSIVE;
    int fd = -1, bad = getaddrinfo(host, port, &hints, &found) == 0 ? 0 : ENOENT;
    veree_dispose(host);
    for (struct addrinfo *a = bad ? NULL : found; a && fd < 0; a = a->ai_next) {
        int on = 1, s = socket(a->ai_family, a->ai_socktype, a->ai_protocol);
        if (s >= 0) {
            veree_socket_setup(s);
            setsockopt(s, SOL_SOCKET, SO_REUSEADDR, &on, sizeof on);
            if (bind(s, a->ai_addr, a->ai_addrlen) == 0 && listen(s, 128) == 0) fd = s;
        }
        bad = fd < 0 ? errno : 0;
        if (fd < 0 && s >= 0) close(s);
    }
    if (found) freeaddrinfo(found);
    if (bad) {
        if (identity) veree_identity_free(identity);
        veree_dispose(identity);
        *err = veree_failure("listen on", address, bad);
        return false;
    }
    veree_port *made = veree_alloc((int64_t)sizeof *made);
    *made = (veree_port){0, fd, identity, PTHREAD_MUTEX_INITIALIZER, NULL, 0, NULL};
    VEREE_LOCK();
    made->id = *id = ++veree_port_count;
    made->next = veree_ports;
    veree_ports = made;
    VEREE_UNLOCK();
    return true;
}

/* `open_port(address)`. */
VEREE_RT bool veree_open_port(veree_str address, int64_t *id, veree_str *err) {
    return veree_listen(address, NULL, id, err);
}

/* `open_port_tls(address, certificate, key)`. */
VEREE_RT bool veree_open_port_tls(veree_str address, veree_str cert, veree_str key, int64_t *id, veree_str *err) {
    veree_str pair[2] = {cert, key};
    return veree_listen(address, pair, id, err);
}

/* A failure about the port or connection numbered `id`. */
VEREE_RT veree_str veree_failure_at(const char *verb, int64_t id, int bad) {
    char buf[32];
    int n = snprintf(buf, sizeof buf, "%" PRId64, id);
    return veree_failure(verb, (veree_str){buf, n, NULL}, bad);
}

/* Take what `c` has sent: 1 once its request is whole, 0 while it is not,
   -1 when the connection is to be closed. */
VEREE_RT int veree_take_request(veree_conn *c) {
    char buf[16384];
    for (;;) {
        ssize_t r = read(c->fd, buf, sizeof buf);
        if (r < 0 && errno == EINTR) continue;
        if (r < 0 && errno == EAGAIN) return veree_millis() < c->until ? 0 : -1;
        if (r <= 0) return -1;
        veree_sb_push(&c->got, buf, r);
        int64_t len = veree_request_len(veree_sb_bytes(&c->got), c->got.len);
        if (len < 0) {
            sigset_t old;
            veree_quiet(&old);
            ssize_t w = write(c->fd, VEREE_REFUSAL, sizeof VEREE_REFUSAL - 1);
            veree_unquiet(&old);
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

VEREE_RT void veree_close_conn(veree_conn *c) {
    /* Closed with something unread, the system would throw away what the
       other side has not read yet. */
    char buf[4096];
    for (int i = 0; i < 64 && read(c->fd, buf, sizeof buf) > 0; i++) {
    }
    close(c->fd);
    if (c->relay) veree_relay_leave(c->relay);
    veree_dispose(c->got.owner);
    veree_dispose(c);
}

/* Wait until one connection of `port` has sent a whole request. */
VEREE_RT veree_conn *veree_wait_request(veree_port *port, int *bad) {
    for (;;) {
        struct pollfd ready[VEREE_COMING_MAX + 1];
        int64_t now = veree_millis(), wait = -1;
        nfds_t n = 0;
        for (veree_conn **at = &port->coming; *at;) {
            veree_conn *c = *at;
            int got = veree_take_request(c);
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
            veree_close_conn(c);
        }
        if (port->count < VEREE_COMING_MAX) ready[n++] = (struct pollfd){port->fd, POLLIN, 0};
        if (poll(ready, n, (int)wait) <= 0 || ready[n - 1].fd != port->fd || !ready[n - 1].revents) continue;
        int fd = accept(port->fd, NULL, NULL);
        if (fd < 0) {
            if (errno == EAGAIN || errno == EINTR || errno == ECONNABORTED) continue;
            *bad = errno;
            return NULL;
        }
        veree_socket_setup(fd);
        veree_relay *relay = NULL;
        if (port->identity) fd = veree_relay_start(fd, port->identity, &relay);
        if (fd < 0) continue;
        veree_conn *c = veree_alloc((int64_t)sizeof *c), **end = &port->coming;
        *c = (veree_conn){0, fd, relay, {0}, veree_millis() + 30000, NULL};
        while (*end) end = &(*end)->next;
        *end = c;
        port->count++;
    }
}

/* `next_request(port)`: wait for a request; the number of its connection. */
VEREE_RT bool veree_next_request(int64_t id, int64_t *conn, veree_str *err) {
    VEREE_LOCK();
    veree_port *port = veree_ports;
    while (port && port->id != id) port = port->next;
    VEREE_UNLOCK();
    int bad = VEREE_NOT_OPEN;
    veree_conn *c = NULL;
    if (port) {
        fflush(stdout);
        pthread_mutex_lock(&port->turn);
        c = veree_wait_request(port, &bad);
        pthread_mutex_unlock(&port->turn);
    }
    if (c == NULL) {
        *err = veree_failure_at("take a request from", id, bad);
        return false;
    }
    VEREE_LOCK();
    c->id = *conn = ++veree_conn_count;
    c->next = veree_conns;
    veree_conns = c;
    VEREE_UNLOCK();
    return true;
}

/* `read_request(conn)`: the request's text, empty if it is answered. */
VEREE_RT veree_str veree_read_request(int64_t id) {
    veree_sb sb = {0};
    VEREE_LOCK();
    veree_conn *c = veree_conns;
    while (c && c->id != id) c = c->next;
    if (c) veree_sb_push(&sb, veree_sb_bytes(&c->got), c->got.len);
    VEREE_UNLOCK();
    return veree_sb_text(&sb);
}

/* `send_reply(conn, text)`: answer, and close the connection. */
VEREE_RT bool veree_send_reply(int64_t id, veree_str text, veree_str *err) {
    VEREE_LOCK();
    veree_conn **at = &veree_conns;
    while (*at && (*at)->id != id) at = &(*at)->next;
    veree_conn *c = *at;
    if (c) *at = c->next;
    VEREE_UNLOCK();
    int bad = c ? 0 : VEREE_NOT_OPEN;
    if (c) {
        sigset_t old;
        veree_quiet(&old);
        for (int64_t sent = 0; bad == 0 && sent < text.len;) {
            ssize_t w = write(c->fd, text.ptr + sent, (size_t)(text.len - sent));
            if (w >= 0) sent += w;
            else if (errno == EAGAIN) bad = veree_ready(c->fd, POLLOUT) ? 0 : errno;
            else if (errno != EINTR) bad = errno;
        }
        veree_unquiet(&old);
        shutdown(c->fd, SHUT_WR);
        if (c->relay && bad == 0) bad = veree_relay_end(c->fd, c->relay);
        veree_close_conn(c);
    }
    if (bad) *err = veree_failure_at("reply to", id, bad);
    return bad == 0;
}
