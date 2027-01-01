
/* ---- Files, programs and the command line (veree-ast tast/system.rs):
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
VEREE_STATE(int, veree_argc, 0);
VEREE_STATE(char **, veree_argv, NULL);

/* Runs the program's `main` on a thread with a 1 GiB stack (reserved,
   used as needed), so that deep recursion meets the call-depth trap, as
   in the interpreter, before the system's stack ends. Without a thread,
   `main` runs on the first one. */
typedef void (*veree_main_t)(void);
VEREE_STATE(veree_main_t, veree_main_fn, NULL);

static void *veree_main_thread(void *arg) {
    (void)arg;
    veree_main_fn();
    veree_thread_end();
    return NULL;
}

VEREE_RT int veree_run_main(int argc, char **argv, void (*run)(void)) {
    veree_argc = argc;
    veree_argv = argv;
    veree_main_fn = run;
#ifdef VEREE_THREADS
    veree_table_key();
#endif
#ifdef VEREE_WIPE
    /* What was read stays in no buffer of the C library's. */
    setvbuf(stdin, NULL, _IONBF, 0);
#endif
    pthread_attr_t attr;
    pthread_t thread;
    if (pthread_attr_init(&attr) == 0 && pthread_attr_setstacksize(&attr, (size_t)1 << 30) == 0 &&
        pthread_create(&thread, &attr, veree_main_thread, NULL) == 0) {
        pthread_join(thread, NULL);
        return 0;
    }
    run();
    return 0;
}

/* A copy of `s` ending in NUL, for the system's functions. */
VEREE_RT char *veree_cstr(veree_str s) {
    char *p = veree_alloc(s.len + 1);
    if (s.len > 0) memcpy(p, s.ptr, (size_t)s.len);
    p[s.len] = 0;
    return p;
}

/* The system ends a name at a NUL: one that holds a NUL would name
   something else, so it names nothing. */
VEREE_RT bool veree_holds_nul(veree_str s) {
    return s.len > 0 && memchr(s.ptr, 0, (size_t)s.len) != NULL;
}

VEREE_RT veree_str veree_from_c(const char *p) {
    veree_str s = {p, (int64_t)strlen(p), NULL};
    return s;
}

/* Errors of the network (runtime_net.c) that are none of the system's. */
#define VEREE_NO_ADDRESS (-1)
#define VEREE_BAD_CERT (-2)
#define VEREE_NO_TLS (-3)
#define VEREE_NOT_OPEN (-4)
#define VEREE_BAD_PAIR (-5)

VEREE_RT veree_str veree_failure(const char *verb, veree_str what, int err) {
    const char *reason = err == ENOENT                   ? "not found"
                         : err == EACCES || err == EPERM ? "permission denied"
                         : err == ECONNREFUSED           ? "connection refused"
                         : err == ETIMEDOUT              ? "timed out"
                         : err == EADDRINUSE             ? "already in use"
                         : err == VEREE_NO_ADDRESS        ? "not an address like `host:80`"
                         : err == VEREE_BAD_CERT          ? "certificate not trusted"
                         : err == VEREE_NO_TLS            ? "no TLS library"
                         : err == VEREE_NOT_OPEN          ? "not open"
                         : err == VEREE_BAD_PAIR          ? "not a certificate and its key"
                                                         : "failed";
    veree_sb sb = {0};
    veree_sb_push(&sb, "cannot ", 7);
    veree_sb_push(&sb, verb, (int64_t)strlen(verb));
    veree_sb_push(&sb, " `", 2);
    veree_sb_str(&sb, what);
    veree_sb_push(&sb, "`: ", 3);
    veree_sb_push(&sb, reason, (int64_t)strlen(reason));
    return veree_sb_done(&sb);
}

VEREE_RT bool veree_read_file(veree_str path, veree_str *out) {
    if (veree_holds_nul(path)) {
        *out = veree_failure("read", path, EINVAL);
        return false;
    }
    char *name = veree_cstr(path);
    FILE *f = fopen(name, "rb");
    int bad = errno;
    veree_dispose(name);
    if (!f) {
        *out = veree_failure("read", path, bad);
        return false;
    }
    veree_sb sb = {0};
    char buf[4096];
    size_t n;
    while ((n = fread(buf, 1, sizeof buf, f)) > 0) veree_sb_push(&sb, buf, (int64_t)n);
    bad = ferror(f);
    int err = errno;
    fclose(f);
    if (bad) {
        veree_dispose(sb.owner);
        *out = veree_failure("read", path, err);
        return false;
    }
    *out = veree_sb_text(&sb);
    return true;
}

VEREE_RT bool veree_write_file(veree_str path, veree_str text, veree_str *err) {
    if (veree_holds_nul(path)) {
        *err = veree_failure("write", path, EINVAL);
        return false;
    }
    char *name = veree_cstr(path);
    FILE *f = fopen(name, "wb");
    int e = errno;
    veree_dispose(name);
    if (!f) {
        *err = veree_failure("write", path, e);
        return false;
    }
    bool ok = text.len == 0 || fwrite(text.ptr, 1, (size_t)text.len, f) == (size_t)text.len;
    e = errno;
    if (fclose(f) != 0 && ok) {
        ok = false;
        e = errno;
    }
    if (!ok) *err = veree_failure("write", path, e);
    return ok;
}

VEREE_RT void veree_free_words(char **argv) {
    for (int64_t i = 0; argv[i] != NULL; i++) veree_dispose(argv[i]);
    veree_dispose(argv);
}

/* Run `name` with `n` words, give it `input`, and take what it writes. */
VEREE_RT bool veree_run_program(veree_str name, const veree_str *words, int64_t n, veree_str input,
                              int64_t *code, veree_str *out, veree_str *err) {
    bool bad = veree_holds_nul(name);
    for (int64_t i = 0; i < n; i++) bad = bad || veree_holds_nul(words[i]);
    if (bad) {
        *err = veree_failure("run", name, EINVAL);
        return false;
    }
    char **argv = veree_alloc((n + 2) * (int64_t)sizeof(char *));
    argv[0] = veree_cstr(name);
    for (int64_t i = 0; i < n; i++) argv[i + 1] = veree_cstr(words[i]);
    argv[n + 1] = NULL;
    int in[2], o[2], e[2];
    if (pipe(in) != 0 || pipe(o) != 0 || pipe(e) != 0) {
        *err = veree_failure("run", name, errno);
        veree_free_words(argv);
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
    veree_free_words(argv);
    close(in[0]);
    close(o[1]);
    close(e[1]);
    if (rc != 0) {
        close(in[1]);
        close(o[0]);
        close(e[0]);
        *err = veree_failure("run", name, rc);
        return false;
    }
    /* A program that stops reading must not stop this one. */
    void (*old)(int) = signal(SIGPIPE, SIG_IGN);
    fcntl(in[1], F_SETFL, fcntl(in[1], F_GETFL) | O_NONBLOCK);
    veree_sb so = {0}, se = {0};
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
                veree_sb_push(fd == fo ? &so : &se, buf, r);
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
    *out = veree_sb_text(&so);
    *err = veree_sb_text(&se);
    return true;
}

/* `eprint(x)`: the text and a line break on the error output. */
VEREE_RT veree_unit veree_eprint(veree_str s) {
    VEREE_LOCK();
    fflush(stdout);
    fwrite(s.ptr, 1, (size_t)s.len, stderr);
    fputc('\n', stderr);
    VEREE_UNLOCK();
    return 0;
}

/* `exit(code)`: end the program, keeping what it printed. */
VEREE_RT veree_unit veree_exit(int64_t code, const char *loc) {
    if (code < 0 || code > 255) {
        char msg[64];
        snprintf(msg, sizeof msg, "exit code %lld is not between 0 and 255", (long long)code);
        veree_trap(loc, msg);
    }
    veree_stopping();
    fflush(stdout);
    fflush(stderr);
    exit((int)code);
}
