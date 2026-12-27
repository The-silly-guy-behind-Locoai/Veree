
/* ---- Files, programs and the command line (veri-ast tast/system.rs):
   the same values and messages as the interpreter. A failure is
   `cannot VERB `WHAT`: REASON`, the reason one of a few fixed texts. */
#include <errno.h>
#include <fcntl.h>
#include <netdb.h>
#include <poll.h>
#include <pthread.h>
#include <signal.h>
#include <spawn.h>
#include <sys/socket.h>
#include <sys/wait.h>

extern char **environ;
VERI_STATE(int, veri_argc, 0);
VERI_STATE(char **, veri_argv, NULL);

/* Runs the program's `main` on a thread with a 1 GiB stack (reserved,
   used as needed), so that deep recursion meets the call-depth trap, as
   in the interpreter, before the system's stack ends. Without a thread,
   `main` runs on the first one. */
typedef void (*veri_main_t)(void);
VERI_STATE(veri_main_t, veri_main_fn, NULL);

static void *veri_main_thread(void *arg) {
    (void)arg;
    veri_main_fn();
    veri_thread_end();
    return NULL;
}

VERI_RT int veri_run_main(int argc, char **argv, void (*run)(void)) {
    veri_argc = argc;
    veri_argv = argv;
    veri_main_fn = run;
#ifdef VERI_WIPE
    /* What was read stays in no buffer of the C library's. */
    setvbuf(stdin, NULL, _IONBF, 0);
#endif
    pthread_attr_t attr;
    pthread_t thread;
    if (pthread_attr_init(&attr) == 0 && pthread_attr_setstacksize(&attr, (size_t)1 << 30) == 0 &&
        pthread_create(&thread, &attr, veri_main_thread, NULL) == 0) {
        pthread_join(thread, NULL);
        return 0;
    }
    run();
    return 0;
}

/* A copy of `s` ending in NUL, for the system's functions. */
VERI_RT char *veri_cstr(veri_str s) {
    char *p = veri_alloc(s.len + 1);
    if (s.len > 0) memcpy(p, s.ptr, (size_t)s.len);
    p[s.len] = 0;
    return p;
}

VERI_RT veri_str veri_from_c(const char *p) {
    veri_str s = {p, (int64_t)strlen(p), NULL};
    return s;
}

/* An error of `exchange` that is none of the system's. */
#define VERI_NO_ADDRESS (-1)

VERI_RT veri_str veri_failure(const char *verb, veri_str what, int err) {
    const char *reason = err == ENOENT                   ? "not found"
                         : err == EACCES || err == EPERM ? "permission denied"
                         : err == ECONNREFUSED           ? "connection refused"
                         : err == ETIMEDOUT              ? "timed out"
                         : err == VERI_NO_ADDRESS        ? "not an address like `host:80`"
                                                         : "failed";
    veri_sb sb = {0};
    veri_sb_push(&sb, "cannot ", 7);
    veri_sb_push(&sb, verb, (int64_t)strlen(verb));
    veri_sb_push(&sb, " `", 2);
    veri_sb_str(&sb, what);
    veri_sb_push(&sb, "`: ", 3);
    veri_sb_push(&sb, reason, (int64_t)strlen(reason));
    return veri_sb_done(&sb);
}

VERI_RT bool veri_read_file(veri_str path, veri_str *out) {
    char *name = veri_cstr(path);
    FILE *f = fopen(name, "rb");
    int bad = errno;
    veri_dispose(name);
    if (!f) {
        *out = veri_failure("read", path, bad);
        return false;
    }
    veri_sb sb = {0};
    char buf[4096];
    size_t n;
    while ((n = fread(buf, 1, sizeof buf, f)) > 0) veri_sb_push(&sb, buf, (int64_t)n);
    bad = ferror(f);
    int err = errno;
    fclose(f);
    if (bad) {
        veri_dispose(sb.owner);
        *out = veri_failure("read", path, err);
        return false;
    }
    *out = veri_sb_text(&sb);
    return true;
}

VERI_RT bool veri_write_file(veri_str path, veri_str text, veri_str *err) {
    char *name = veri_cstr(path);
    FILE *f = fopen(name, "wb");
    int e = errno;
    veri_dispose(name);
    if (!f) {
        *err = veri_failure("write", path, e);
        return false;
    }
    bool ok = text.len == 0 || fwrite(text.ptr, 1, (size_t)text.len, f) == (size_t)text.len;
    e = errno;
    if (fclose(f) != 0 && ok) {
        ok = false;
        e = errno;
    }
    if (!ok) *err = veri_failure("write", path, e);
    return ok;
}

VERI_RT void veri_free_words(char **argv) {
    for (int64_t i = 0; argv[i] != NULL; i++) veri_dispose(argv[i]);
    veri_dispose(argv);
}

/* Run `name` with `n` words, give it `input`, and take what it writes. */
VERI_RT bool veri_run_program(veri_str name, const veri_str *words, int64_t n, veri_str input,
                              int64_t *code, veri_str *out, veri_str *err) {
    char **argv = veri_alloc((n + 2) * (int64_t)sizeof(char *));
    argv[0] = veri_cstr(name);
    for (int64_t i = 0; i < n; i++) argv[i + 1] = veri_cstr(words[i]);
    argv[n + 1] = NULL;
    int in[2], o[2], e[2];
    if (pipe(in) != 0 || pipe(o) != 0 || pipe(e) != 0) {
        *err = veri_failure("run", name, errno);
        veri_free_words(argv);
        return false;
    }
    posix_spawn_file_actions_t fa;
    posix_spawn_file_actions_init(&fa);
    posix_spawn_file_actions_adddup2(&fa, in[0], 0);
    posix_spawn_file_actions_adddup2(&fa, o[1], 1);
    posix_spawn_file_actions_adddup2(&fa, e[1], 2);
    int ends[6] = {in[0], in[1], o[0], o[1], e[0], e[1]};
    for (int i = 0; i < 6; i++) posix_spawn_file_actions_addclose(&fa, ends[i]);
    pid_t pid;
    int rc = posix_spawnp(&pid, argv[0], &fa, NULL, argv, environ);
    posix_spawn_file_actions_destroy(&fa);
    veri_free_words(argv);
    close(in[0]);
    close(o[1]);
    close(e[1]);
    if (rc != 0) {
        close(in[1]);
        close(o[0]);
        close(e[0]);
        *err = veri_failure("run", name, rc);
        return false;
    }
    /* A program that stops reading must not stop this one. */
    void (*old)(int) = signal(SIGPIPE, SIG_IGN);
    fcntl(in[1], F_SETFL, fcntl(in[1], F_GETFL) | O_NONBLOCK);
    veri_sb so = {0}, se = {0};
    int64_t sent = 0;
    int fin = in[1], fo = o[0], fe = e[0];
    if (input.len == 0) {
        close(fin);
        fin = -1;
    }
    while (fo >= 0 || fe >= 0) {
        struct pollfd p[3];
        int k = 0;
        if (fin >= 0) p[k++] = (struct pollfd){fin, POLLOUT, 0};
        if (fo >= 0) p[k++] = (struct pollfd){fo, POLLIN, 0};
        if (fe >= 0) p[k++] = (struct pollfd){fe, POLLIN, 0};
        if (poll(p, (nfds_t)k, -1) < 0) {
            if (errno == EINTR) continue;
            break;
        }
        for (int j = 0; j < k; j++) {
            if (!p[j].revents) continue;
            int fd = p[j].fd;
            if (fd == fin) {
                ssize_t w = write(fin, input.ptr + sent, (size_t)(input.len - sent));
                if (w > 0) sent += w;
                if ((w < 0 && errno != EAGAIN && errno != EINTR) || sent == input.len) {
                    close(fin);
                    fin = -1;
                }
                continue;
            }
            char buf[4096];
            ssize_t r = read(fd, buf, sizeof buf);
            if (r > 0) {
                veri_sb_push(fd == fo ? &so : &se, buf, r);
            } else if (r == 0 || (errno != EINTR && errno != EAGAIN)) {
                close(fd);
                if (fd == fo) fo = -1;
                else fe = -1;
            }
        }
    }
    if (fin >= 0) close(fin);
    if (fo >= 0) close(fo);
    if (fe >= 0) close(fe);
    int status = 0;
    while (waitpid(pid, &status, 0) < 0 && errno == EINTR) {
    }
    signal(SIGPIPE, old);
    *code = WIFEXITED(status) ? WEXITSTATUS(status) : WIFSIGNALED(status) ? 128 + WTERMSIG(status) : -1;
    *out = veri_sb_text(&so);
    *err = veri_sb_text(&se);
    return true;
}

/* Whether `fd` is ready for one of `events` within 30 seconds; if not,
   `errno` says why. */
VERI_RT short veri_ready(int fd, short events) {
    struct pollfd p = {fd, events, 0};
    int n;
    while ((n = poll(&p, 1, 30000)) < 0 && errno == EINTR) {
    }
    if (n == 0) errno = ETIMEDOUT;
    return n > 0 ? p.revents : 0;
}

/* A connection to one address, or -1 with `errno` set. Its reads and
   writes do not wait. */
VERI_RT int veri_connect(const struct addrinfo *a) {
    int fd = socket(a->ai_family, a->ai_socktype, a->ai_protocol);
    if (fd < 0) return -1;
    fcntl(fd, F_SETFD, FD_CLOEXEC);
    fcntl(fd, F_SETFL, fcntl(fd, F_GETFL) | O_NONBLOCK);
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

/* `exchange(address, data)`: send `data` to `host:port` and take what
   comes back until the other side closes. */
VERI_RT bool veri_exchange(veri_str address, veri_str data, veri_str *out) {
    int64_t colon = -1, port = 0;
    bool good = true;
    for (int64_t i = 0; i < address.len; i++) {
        char c = address.ptr[i];
        bool digit = c >= '0' && c <= '9';
        if (c == ':' && colon < 0) colon = i;
        else if (colon >= 0 && (!digit || (port = port * 10 + (c - '0')) > 65535)) good = false;
        else if (!digit && !((c | 32) >= 'a' && (c | 32) <= 'z') && c != '-' && c != '.' && c != '_') good = false;
        if (!good) break;
    }
    if (!good || colon < 1 || port == 0 || address.len - colon > 6) {
        *out = veri_failure("reach", address, VERI_NO_ADDRESS);
        return false;
    }
    char *host = veri_cstr(address);
    host[colon] = 0;
    struct addrinfo hints = {0}, *found = NULL;
    hints.ai_socktype = SOCK_STREAM;
    int fd = -1, bad = getaddrinfo(host, host + colon + 1, &hints, &found) == 0 ? 0 : ENOENT;
    for (struct addrinfo *a = bad ? NULL : found; a && fd < 0; a = a->ai_next) {
        fd = veri_connect(a);
        bad = fd < 0 ? errno : 0;
    }
    if (found) freeaddrinfo(found);
    veri_dispose(host);
    /* A side that stops reading must not stop this program. */
    void (*old)(int) = signal(SIGPIPE, SIG_IGN);
    veri_sb sb = {0};
    int64_t sent = 0;
    while (bad == 0) {
        short ready = veri_ready(fd, sent < data.len ? POLLIN | POLLOUT : POLLIN);
        if (ready == 0) bad = errno;
        if (ready & POLLOUT) {
            ssize_t w = write(fd, data.ptr + sent, (size_t)(data.len - sent));
            if (w > 0) sent += w;
            else if (errno != EAGAIN && errno != EINTR) sent = data.len;
        }
        if (ready & ~POLLOUT) {
            char buf[4096];
            ssize_t r = read(fd, buf, sizeof buf);
            if (r == 0) break;
            if (r > 0) veri_sb_push(&sb, buf, r);
            else if (errno != EAGAIN && errno != EINTR) bad = errno;
        }
    }
    signal(SIGPIPE, old);
    if (fd >= 0) close(fd);
    if (bad) {
        veri_dispose(sb.owner);
        *out = veri_failure("reach", address, bad);
        return false;
    }
    *out = veri_sb_text(&sb);
    return true;
}

/* `eprint(x)`: the text and a line break on the error output. */
VERI_RT veri_unit veri_eprint(veri_str s) {
    VERI_LOCK();
    fflush(stdout);
    fwrite(s.ptr, 1, (size_t)s.len, stderr);
    fputc('\n', stderr);
    VERI_UNLOCK();
    return 0;
}

/* `exit(code)`: end the program, keeping what it printed. */
VERI_RT veri_unit veri_exit(int64_t code, const char *loc) {
    if (code < 0 || code > 255) {
        char msg[64];
        snprintf(msg, sizeof msg, "exit code %lld is not between 0 and 255", (long long)code);
        veri_trap(loc, msg);
    }
    veri_stopping();
    fflush(stdout);
    fflush(stderr);
    exit((int)code);
}
