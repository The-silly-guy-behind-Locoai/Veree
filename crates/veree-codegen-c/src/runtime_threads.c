
/* ---- Tasks on threads (VEREE_THREADS; veree-codegen-c src/threads.rs).
   A task runs on a thread of its own while fewer tasks run than there are
   processors (VEREE_THREADS_MAX in the environment changes that), and
   inline in the code that spawns it otherwise, which is one of the orders
   the explorer tries. A `scope:` waits for its tasks. Locks are cells
   with the mutex: a task waits while another holds the lock it wants,
   and the program stops when every task waits (a deadlock). */
#ifdef VEREE_THREADS
typedef struct veree_scope {
    int64_t pending; /* tasks started on threads and not ended */
    struct veree_scope *outer;
} veree_scope;

VEREE_STATE(pthread_cond_t, veree_changed, PTHREAD_COND_INITIALIZER);
/* Under the mutex: threads not waiting (main's included), threads
   waiting, how often waiters were woken, and task threads running. */
VEREE_STATE(int64_t, veree_running, 1);
VEREE_STATE(int64_t, veree_waiting, 0);
VEREE_STATE(uint64_t, veree_wakes, 0);
VEREE_STATE(int64_t, veree_tasks, 0);
VEREE_STATE(int64_t, veree_tasks_max, 0);
/* Where a task last began to wait for a lock: a deadlock is reported
   there, not where `main` waits for its tasks, whichever notices it. */
VEREE_STATE(const char *, veree_blocked_at, NULL);
VEREE_STATE(VEREE_TLS veree_scope *, veree_scope_now, NULL);
/* The locks this thread's task holds. */
VEREE_STATE(VEREE_TLS bool **, veree_mine, NULL);
VEREE_STATE(VEREE_TLS int64_t, veree_mine_len, 0);
VEREE_STATE(VEREE_TLS int64_t, veree_mine_cap, 0);

/* Wait, under the mutex, until another thread changes something. */
VEREE_RT void veree_wait(const char *loc) {
    veree_running--;
    veree_waiting++;
    if (veree_running == 0) {
        const char *at = veree_blocked_at != NULL ? veree_blocked_at : loc;
        veree_trap(at, "deadlock: every task waits for a lock another task holds");
    }
    uint64_t seen = veree_wakes;
    while (seen == veree_wakes) pthread_cond_wait(&veree_changed, &veree_mutex);
}

/* Under the mutex: every waiting thread runs again, to look once more. */
VEREE_RT void veree_wake(void) {
    veree_running += veree_waiting;
    veree_waiting = 0;
    veree_wakes++;
    pthread_cond_broadcast(&veree_changed);
}

VEREE_RT void veree_scope_begin(veree_scope *sc) {
    sc->pending = 0;
    sc->outer = veree_scope_now;
    veree_scope_now = sc;
}

VEREE_RT void veree_scope_end(veree_scope *sc, const char *loc) {
    VEREE_LOCK();
    while (sc->pending > 0) veree_wait(loc);
    VEREE_UNLOCK();
    veree_scope_now = sc->outer;
}

typedef struct {
    void (*run)(void *, int64_t);
    void *env;
    veree_scope *scope;
    int64_t depth;
} veree_start_t;

static void *veree_task_thread(void *p) {
    veree_start_t *s = p;
    /* Calls nest on the spawning code's, as when the task runs inline. */
    s->run(s->env, s->depth);
    veree_thread_end();
    VEREE_LOCK();
    s->scope->pending--;
    veree_running--;
    veree_tasks--;
    veree_wake();
    VEREE_UNLOCK();
    veree_dispose(s);
    return NULL;
}

VEREE_RT int64_t veree_threads_max(void) {
    if (veree_tasks_max == 0) {
        uint64_t n;
        long cpus = sysconf(_SC_NPROCESSORS_ONLN);
        veree_tasks_max = veree_env_number("VEREE_THREADS_MAX", &n) ? (int64_t)n : cpus > 1 ? cpus : 1;
    }
    return veree_tasks_max;
}

VEREE_RT void veree_spawn(void (*run)(void *, int64_t), void *env, int64_t depth) {
    veree_scope *sc = veree_scope_now;
    VEREE_LOCK();
    bool thread = veree_tasks < veree_threads_max();
    if (thread) {
        sc->pending++;
        veree_running++;
        veree_tasks++;
    }
    VEREE_UNLOCK();
    if (thread) {
        veree_start_t *s = malloc(sizeof *s);
        pthread_attr_t attr;
        pthread_t t;
        /* Room for the call-depth trap to come first, as for `main`. */
        size_t stack = (size_t)VEREE_MAX_DEPTH * 1024;
        if (stack < ((size_t)1 << 23)) stack = (size_t)1 << 23;
        if (stack > ((size_t)1 << 30)) stack = (size_t)1 << 30;
        if (s != NULL && pthread_attr_init(&attr) == 0 && pthread_attr_setstacksize(&attr, stack) == 0) {
            *s = (veree_start_t){run, env, sc, depth};
            if (pthread_create(&t, &attr, veree_task_thread, s) == 0) {
                pthread_detach(t);
                return;
            }
        }
        veree_dispose(s);
        VEREE_LOCK();
        sc->pending--;
        veree_running--;
        veree_tasks--;
        VEREE_UNLOCK();
    }
    run(env, depth);
}

VEREE_RT void veree_acquire(bool *held, const char *loc, const char *again) {
    VEREE_LOCK();
    for (int64_t i = 0; i < veree_mine_len; i++) {
        if (veree_mine[i] == held) veree_trap(loc, again);
    }
    while (*held) {
        veree_blocked_at = loc;
        veree_wait(loc);
    }
    *held = true;
    if (veree_mine_len == veree_mine_cap) {
        veree_mine_cap = veree_mine_cap * 2 + 4;
        veree_mine = realloc(veree_mine, (size_t)veree_mine_cap * sizeof *veree_mine);
        if (veree_mine == NULL) veree_trap(loc, "out of memory");
    }
    veree_mine[veree_mine_len++] = held;
    veree_held++;
    VEREE_UNLOCK();
}

VEREE_RT void veree_release(bool *held, const char *loc, const char *free_msg) {
    VEREE_LOCK();
    int64_t at = -1;
    for (int64_t i = 0; i < veree_mine_len; i++) {
        if (veree_mine[i] == held) at = i;
    }
    if (at < 0 || !*held) veree_trap(loc, free_msg);
    veree_mine[at] = veree_mine[--veree_mine_len];
    if (veree_mine_len == 0) {
        veree_dispose(veree_mine);
        veree_mine = NULL;
        veree_mine_cap = 0;
    }
    *held = false;
    veree_held--;
    veree_wake();
    VEREE_UNLOCK();
}
#endif
