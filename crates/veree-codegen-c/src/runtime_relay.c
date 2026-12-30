
/* ---- A thread for each connection of a server with TLS: it agrees on
   keys with the client and passes on what is said, so that the program's
   side of the connection is a plain socket, read and answered as any
   other. `fd` is the client's connection, `inner` this side of the socket
   pair whose other side the program's connection has. `users` counts who
   still holds it. */
typedef struct {
    int fd, inner;
    const veree_identity *id;
    int bad, users;
} veree_relay;

VEREE_RT void veree_relay_leave(veree_relay *r) {
    if (__atomic_sub_fetch(&r->users, 1, __ATOMIC_ACQ_REL) == 0) veree_dispose(r);
}

/* Agree on keys with the client; 0, or the error. The program has nothing
   to say yet, so when its side is ready, it has closed it. */
VEREE_RT int veree_relay_greet(veree_relay *r, veree_tls *t) {
    if (!veree_tls_server(t, r->id)) return EPROTO;
    t->wants = POLLIN;
    for (bool first = true;;) {
        char kind;
        if (first && recv(r->fd, &kind, 1, MSG_PEEK) == 1) {
            /* A client that speaks no TLS (which starts with 22) would
               wait for an answer, and the library for more. */
            if (kind != 22) return EPROTO;
            first = false;
        }
        int done = first ? 0 : veree_tls_accept(t);
        if (done) return done > 0 ? 0 : EPROTO;
        struct pollfd p[2] = {{r->fd, t->wants, 0}, {r->inner, POLLIN, 0}};
        int n = poll(p, 2, 30000);
        if (n == 0 || p[1].revents) return ETIMEDOUT;
    }
}

/* Pass on what both sides say until the program has said everything (its
   answer) and the client has it: 0, or the error. */
VEREE_RT int veree_relay_pass(veree_relay *r, veree_tls *t) {
    char in[16384], out[16384];
    int64_t in_at = 0, in_n = 0, out_at = 0, out_n = 0, until = 0;
    bool hears = true, ended = false;
    for (;;) {
        bool moved = false;
        short wants = 0;
        if (hears && in_n == 0) {
            int64_t n = veree_tls_read(t, in, sizeof in);
            if (n == -2) return errno;
            if (n == 0) {
                hears = false;
                shutdown(r->inner, SHUT_WR);
            } else if (n > 0) {
                in_at = 0;
                in_n = n;
                moved = true;
            } else {
                wants = t->wants;
            }
        }
        if (in_n > 0) {
            ssize_t n = write(r->inner, in + in_at, (size_t)in_n);
            if (n > 0) {
                in_at += n;
                in_n -= n;
                moved = true;
            } else if (n < 0 && errno != EAGAIN && errno != EINTR) {
                /* The program takes no more. */
                hears = false;
                in_n = 0;
            }
        }
        if (!ended && out_n == 0) {
            ssize_t n = read(r->inner, out, sizeof out);
            if (n > 0) {
                out_at = 0;
                out_n = n;
                until = veree_millis() + 30000;
                moved = true;
            } else if (n == 0 || (errno != EAGAIN && errno != EINTR)) {
                ended = true;
            }
        }
        if (out_n > 0) {
            int64_t n = veree_tls_write(t, out + out_at, out_n);
            if (n < 0) return EPIPE;
            out_at += n;
            out_n -= n;
            if (n > 0) {
                until = veree_millis() + 30000;
                moved = true;
            } else {
                wants |= t->wants;
            }
        }
        if (ended && out_n == 0) return 0;
        /* A client that does not take its answer is waited for as long as
           any other, also if it goes on talking; the program may take its
           time. */
        int64_t left = until - veree_millis();
        if (out_n > 0 && left <= 0) return ETIMEDOUT;
        if (moved) continue;
        short from = (short)((in_n > 0 ? POLLOUT : 0) | (!ended && out_n == 0 ? POLLIN : 0));
        struct pollfd p[2] = {{wants ? r->fd : -1, wants, 0}, {from ? r->inner : -1, from, 0}};
        poll(p, 2, out_n > 0 ? (int)left : -1);
    }
}

static __attribute__((unused)) void *veree_relay_run(void *arg) {
    veree_relay *r = arg;
    sigset_t old;
    veree_quiet(&old);
    veree_tls t = {0};
    t.fd = r->fd;
    int bad = veree_relay_greet(r, &t);
    if (bad == 0) bad = veree_relay_pass(r, &t);
    veree_tls_close(&t);
    shutdown(r->fd, SHUT_WR);
    char buf[4096];
    for (int i = 0; i < 64 && read(r->fd, buf, sizeof buf) > 0; i++) {
    }
    close(r->fd);
    __atomic_store_n(&r->bad, bad, __ATOMIC_RELEASE);
    /* The program's side sees the end, and that `bad` is set. */
    close(r->inner);
    veree_relay_leave(r);
    return NULL;
}

/* Put a relay between the client at `fd` and the program: the program's
   side of it, or -1, and then the client's connection is closed. */
VEREE_RT int veree_relay_start(int fd, const veree_identity *id, veree_relay **made) {
    int pair[2];
    if (socketpair(AF_UNIX, SOCK_STREAM, 0, pair) != 0) {
        close(fd);
        return -1;
    }
    veree_socket_setup(pair[0]);
    veree_socket_setup(pair[1]);
    veree_relay *r = veree_alloc((int64_t)sizeof *r);
    *r = (veree_relay){fd, pair[1], id, 0, 2};
    pthread_t thread;
    if (pthread_create(&thread, NULL, veree_relay_run, r) != 0) {
        close(fd);
        close(pair[0]);
        close(pair[1]);
        veree_dispose(r);
        return -1;
    }
    pthread_detach(thread);
    *made = r;
    return pair[0];
}

/* Once the program has answered over `fd`: wait until the client has the
   answer; 0, or the error. */
VEREE_RT int veree_relay_end(int fd, veree_relay *r) {
    char buf[4096];
    for (;;) {
        ssize_t n = read(fd, buf, sizeof buf);
        if (n == 0) return __atomic_load_n(&r->bad, __ATOMIC_ACQUIRE);
        if (n > 0 || errno == EINTR) continue;
        if (errno != EAGAIN) return errno;
        struct pollfd p = {fd, POLLIN, 0};
        poll(&p, 1, -1);
    }
}
