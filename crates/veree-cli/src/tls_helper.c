
/* ---- The interpreter's TLS. `tls HOST:PORT`: `exchange_tls`, with what
   to send on the input, the reply or the failure's message on the output.
   `tls serve HOST:PORT`: `open_port_tls`; veree-cli src/tls.rs has the other
   side of what is said on the input and the output. */
static veree_str veree_input(int64_t n) {
    veree_sb sb = {0};
    char buf[16384];
    size_t r;
    while (n != 0 && (r = fread(buf, 1, n < 0 || n > 16384 ? 16384 : (size_t)n, stdin)) > 0) {
        veree_sb_push(&sb, buf, (int64_t)r);
        if (n > 0) n -= (int64_t)r;
    }
    return veree_sb_done(&sb);
}

/* Answer with a number and a text, or with the reason at the end of the
   message `text`. */
static void veree_say(bool ok, int64_t number, veree_str text) {
    int64_t from = 0;
    for (int64_t i = 0; !ok && i + 3 <= text.len; i++)
        if (memcmp(text.ptr + i, "`: ", 3) == 0) from = i + 3;
    if (ok) printf("ok %" PRId64 " %" PRId64 "\n", number, text.len);
    else printf("no ");
    fwrite(text.ptr + from, 1, (size_t)(text.len - from), stdout);
    if (!ok) printf("\n");
    fflush(stdout);
}

/* The interpreter is gone when the input's other end is closed, also
   while this program waits for a client. */
static void *veree_watch(void *arg) {
    struct pollfd p = {0, 0, 0};
    while (poll(&p, 1, -1) < 0 || !(p.revents & (POLLHUP | POLLERR | POLLNVAL))) {
    }
    _exit(0);
    return arg;
}

static int veree_serve(const char *address) {
    int64_t port, conn, a, b;
    veree_str none = {"", 0, NULL}, why = none;
    pthread_t thread;
    if (pthread_create(&thread, NULL, veree_watch, NULL) != 0) return 2;
    if (scanf("%" SCNd64 " %" SCNd64, &a, &b) != 2 || getchar() != '\n') return 2;
    veree_str cert = veree_input(a), key = veree_input(b);
    bool ok = veree_open_port_tls(veree_from_c(address), cert, key, &port, &why);
    veree_say(ok, 0, ok ? none : why);
    char line[64];
    while (ok && fgets(line, sizeof line, stdin)) {
        if (strcmp(line, "next\n") == 0) {
            bool got = veree_next_request(port, &conn, &why);
            veree_say(got, conn, got ? veree_read_request(conn) : why);
        } else if (sscanf(line, "reply %" SCNd64 " %" SCNd64, &conn, &b) == 2) {
            bool sent = veree_send_reply(conn, veree_input(b), &why);
            veree_say(sent, 0, sent ? none : why);
        }
        /* Nothing made for this request is used again. */
        veree_drain(0);
    }
    return 0;
}

int main(int argc, char **argv) {
    if (argc == 3 && strcmp(argv[1], "serve") == 0) return veree_serve(argv[2]);
    if (argc != 2) return 2;
    veree_str out;
    bool ok = veree_exchange_tls(veree_from_c(argv[1]), veree_input(-1), &out);
    fwrite(out.ptr, 1, (size_t)out.len, stdout);
    return ok ? 0 : 1;
}
