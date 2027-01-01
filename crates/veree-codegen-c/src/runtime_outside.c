
/* ---- Random numbers and the clock (veree-ast tast/outside.rs): the same
   splitmix64 generator as every backend, seeded by VEREE_SEED (else the
   time), and a fake clock from VEREE_CLOCK (else the real one). */
#include <sys/random.h>
#include <time.h>
#include <unistd.h>

VEREE_STATE(uint64_t, veree_rng_state, 0);
VEREE_STATE(bool, veree_rng_ready, false);
VEREE_STATE(int64_t, veree_fake_clock, 0);
VEREE_STATE(int, veree_clock_mode, 0); /* 0: not read yet, 1: fake, 2: real */

/* The number in environment variable `name`, if it holds one. */
VEREE_RT bool veree_env_number(const char *name, uint64_t *out) {
    const char *v = getenv(name);
    if (!v || !*v) return false;
    char *end;
    *out = v[0] == '-' ? (uint64_t)strtoll(v, &end, 10) : strtoull(v, &end, 10);
    return *end == 0;
}

/* The run's secret for tables, drawn from the system once; fixed by
   VEREE_SEED. With threads, `main` draws it before any starts. */
VEREE_STATE(int64_t, veree_key, -1);

VEREE_RT int64_t veree_table_key_draw(void) {
    uint64_t v;
    if (veree_env_number("VEREE_SEED", &v)) return veree_key = 1234567890123456789;
    if (getentropy(&v, sizeof v) != 0) {
        fprintf(stderr, "runtime error: the system gave no random numbers\n");
        exit(101);
    }
    return veree_key = (int64_t)(v >> 2);
}

VEREE_RT int64_t veree_table_key(void) {
    return veree_key >= 0 ? veree_key : veree_table_key_draw();
}

VEREE_RT int64_t veree_draw(int64_t lo, int64_t hi) {
    if (!veree_rng_ready) {
        if (!veree_env_number("VEREE_SEED", &veree_rng_state)) {
            struct timespec ts;
            clock_gettime(CLOCK_REALTIME, &ts);
            veree_rng_state = ((uint64_t)ts.tv_sec * 1000000000u + (uint64_t)ts.tv_nsec) ^
                             ((uint64_t)getpid() << 32);
        }
        veree_rng_ready = true;
    }
    veree_rng_state += 0x9E3779B97F4A7C15ULL;
    uint64_t z = veree_rng_state;
    z = (z ^ (z >> 30)) * 0xBF58476D1CE4E5B9ULL;
    z = (z ^ (z >> 27)) * 0x94D049BB133111EBULL;
    z ^= z >> 31;
    uint64_t span = (uint64_t)hi - (uint64_t)lo;
    return (int64_t)((uint64_t)lo + z % span);
}

VEREE_RT int64_t veree_random(int64_t lo, int64_t hi, const char *loc) {
    if (lo >= hi) veree_trap(loc, "`random(lo, hi)` needs lo < hi");
    VEREE_LOCK();
    int64_t r = veree_draw(lo, hi);
    VEREE_UNLOCK();
    return r;
}

VEREE_RT int64_t veree_now(void) {
    VEREE_LOCK();
    if (veree_clock_mode == 0) {
        uint64_t start;
        veree_clock_mode = veree_env_number("VEREE_CLOCK", &start) ? 1 : 2;
        veree_fake_clock = (int64_t)start;
    }
    int64_t t;
    if (veree_clock_mode == 1) {
        t = veree_fake_clock;
        veree_fake_clock = (int64_t)((uint64_t)veree_fake_clock + 1);
    } else {
        struct timespec ts;
        clock_gettime(CLOCK_REALTIME, &ts);
        t = (int64_t)ts.tv_sec * 1000 + ts.tv_nsec / 1000000;
    }
    VEREE_UNLOCK();
    return t;
}
