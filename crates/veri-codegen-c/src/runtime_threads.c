
/* ---- Tasks on threads (VERI_THREADS; veri-codegen-c src/threads.rs).
   A task runs on a thread of its own while fewer tasks run than there are
   processors (VERI_THREADS_MAX in the environment changes that), and
   inline in the code that spawns it otherwise, which is one of the orders
   the explorer tries. A `scope:` waits for its tasks. Locks are cells
   with the mutex: a task waits while another holds the lock it wants,
   and the program stops when every task waits (a deadlock). */
#ifdef VERI_THREADS
typedef struct veri_scope {
    int64_t pending; /* tasks started on threads and not ended */
    struct veri_scope *outer;
} veri_scope;

VERI_STATE(pthread_cond_t, veri_changed, PTHREAD_COND_INITIALIZER);
/* Under the mutex: threads not waiting (main's included), threads
   waiting, how often waiters were woken, and task threads running. */
VERI_STATE(int64_t, veri_running, 1);
VERI_STATE(int64_t, veri_waiting, 0);
VERI_STATE(uint64_t, veri_wakes, 0);
VERI_STATE(int64_t, veri_tasks, 0);
VERI_STATE(int64_t, veri_tasks_max, 0);
/* Where a task last began to wait for a lock: a deadlock is reported
   there, not where `main` waits for its tasks, whichever notices it. */
VERI_STATE(const char *, veri_blocked_at, NULL);
VERI_STATE(VERI_TLS veri_scope *, veri_scope_now, NULL);
/* The locks this thread's task holds. */
VERI_STATE(VERI_TLS bool **, veri_mine, NULL);
VERI_STATE(VERI_TLS int64_t, veri_mine_len, 0);
VERI_STATE(VERI_TLS int64_t, veri_mine_cap, 0);

/* Wait, under the mutex, until another thread changes something. */
VERI_RT void veri_wait(const char *loc) {
    veri_running--;
    veri_waiting++;
    if (veri_running == 0) {
        const char *at = veri_blocked_at != NULL ? veri_blocked_at : loc;
        veri_trap(at, "deadlock: every task waits for a lock another task holds");
    }
    uint64_t seen = veri_wakes;
    while (seen == veri_wakes) pthread_cond_wait(&veri_changed, &veri_mutex);
}

/* Under the mutex: every waiting thread runs again, to look once more. */
VERI_RT void veri_wake(void) {
    veri_running += veri_waiting;
    veri_waiting = 0;
    veri_wakes++;
    pthread_cond_broadcast(&veri_changed);
}

VERI_RT void veri_scope_begin(veri_scope *sc) {
    sc->pending = 0;
    sc->outer = veri_scope_now;
    veri_scope_now = sc;
}

VERI_RT void veri_scope_end(veri_scope *sc, const char *loc) {
    VERI_LOCK();
    while (sc->pending > 0) veri_wait(loc);
    VERI_UNLOCK();
    veri_scope_now = sc->outer;
}

typedef struct {
    void (*run)(void *);
    void *env;
    veri_scope *scope;
    int64_t depth;
} veri_start_t;

static void *veri_task_thread(void *p) {
    veri_start_t *s = p;
    /* Calls nest on the spawning code's, as when the task runs inline. */
    veri_depth = s->depth;
    s->run(s->env);
    veri_thread_end();
    VERI_LOCK();
    s->scope->pending--;
    veri_running--;
    veri_tasks--;
    veri_wake();
    VERI_UNLOCK();
    veri_dispose(s);
    return NULL;
}

VERI_RT int64_t veri_threads_max(void) {
    if (veri_tasks_max == 0) {
        uint64_t n;
        long cpus = sysconf(_SC_NPROCESSORS_ONLN);
        veri_tasks_max = veri_env_number("VERI_THREADS_MAX", &n) ? (int64_t)n : cpus > 1 ? cpus : 1;
    }
    return veri_tasks_max;
}

VERI_RT void veri_spawn(void (*run)(void *), void *env) {
    veri_scope *sc = veri_scope_now;
    VERI_LOCK();
    bool thread = veri_tasks < veri_threads_max();
    if (thread) {
        sc->pending++;
        veri_running++;
        veri_tasks++;
    }
    VERI_UNLOCK();
    if (thread) {
        veri_start_t *s = malloc(sizeof *s);
        pthread_attr_t attr;
        pthread_t t;
        /* Room for the call-depth trap to come first, as for `main`. */
        size_t stack = (size_t)VERI_MAX_DEPTH * 1024;
        if (stack < ((size_t)1 << 23)) stack = (size_t)1 << 23;
        if (stack > ((size_t)1 << 30)) stack = (size_t)1 << 30;
        if (s != NULL && pthread_attr_init(&attr) == 0 && pthread_attr_setstacksize(&attr, stack) == 0) {
            *s = (veri_start_t){run, env, sc, veri_depth};
            if (pthread_create(&t, &attr, veri_task_thread, s) == 0) {
                pthread_detach(t);
                return;
            }
        }
        veri_dispose(s);
        VERI_LOCK();
        sc->pending--;
        veri_running--;
        veri_tasks--;
        VERI_UNLOCK();
    }
    run(env);
}

VERI_RT void veri_acquire(bool *held, const char *loc, const char *again) {
    VERI_LOCK();
    for (int64_t i = 0; i < veri_mine_len; i++) {
        if (veri_mine[i] == held) veri_trap(loc, again);
    }
    while (*held) {
        veri_blocked_at = loc;
        veri_wait(loc);
    }
    *held = true;
    if (veri_mine_len == veri_mine_cap) {
        veri_mine_cap = veri_mine_cap * 2 + 4;
        veri_mine = realloc(veri_mine, (size_t)veri_mine_cap * sizeof *veri_mine);
        if (veri_mine == NULL) veri_trap(loc, "out of memory");
    }
    veri_mine[veri_mine_len++] = held;
    veri_held++;
    VERI_UNLOCK();
}

VERI_RT void veri_release(bool *held, const char *loc, const char *free_msg) {
    VERI_LOCK();
    int64_t at = -1;
    for (int64_t i = 0; i < veri_mine_len; i++) {
        if (veri_mine[i] == held) at = i;
    }
    if (at < 0 || !*held) veri_trap(loc, free_msg);
    veri_mine[at] = veri_mine[--veri_mine_len];
    if (veri_mine_len == 0) {
        veri_dispose(veri_mine);
        veri_mine = NULL;
        veri_mine_cap = 0;
    }
    *held = false;
    veri_held--;
    veri_wake();
    VERI_UNLOCK();
}
#endif
