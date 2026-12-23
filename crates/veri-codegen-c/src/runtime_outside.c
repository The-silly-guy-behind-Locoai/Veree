
/* ---- Random numbers and the clock (veri-ast tast/outside.rs): the same
   splitmix64 generator as every backend, seeded by VERI_SEED (else the
   time), and a fake clock from VERI_CLOCK (else the real one). */
#include <time.h>
#include <unistd.h>

VERI_STATE(uint64_t, veri_rng_state, 0);
VERI_STATE(bool, veri_rng_ready, false);
VERI_STATE(int64_t, veri_fake_clock, 0);
VERI_STATE(int, veri_clock_mode, 0); /* 0: not read yet, 1: fake, 2: real */

/* The number in environment variable `name`, if it holds one. */
VERI_RT bool veri_env_number(const char *name, uint64_t *out) {
    const char *v = getenv(name);
    if (!v || !*v) return false;
    char *end;
    *out = v[0] == '-' ? (uint64_t)strtoll(v, &end, 10) : strtoull(v, &end, 10);
    return *end == 0;
}

VERI_RT int64_t veri_draw(int64_t lo, int64_t hi) {
    if (!veri_rng_ready) {
        if (!veri_env_number("VERI_SEED", &veri_rng_state)) {
            struct timespec ts;
            clock_gettime(CLOCK_REALTIME, &ts);
            veri_rng_state = ((uint64_t)ts.tv_sec * 1000000000u + (uint64_t)ts.tv_nsec) ^
                             ((uint64_t)getpid() << 32);
        }
        veri_rng_ready = true;
    }
    veri_rng_state += 0x9E3779B97F4A7C15ULL;
    uint64_t z = veri_rng_state;
    z = (z ^ (z >> 30)) * 0xBF58476D1CE4E5B9ULL;
    z = (z ^ (z >> 27)) * 0x94D049BB133111EBULL;
    z ^= z >> 31;
    uint64_t span = (uint64_t)hi - (uint64_t)lo;
    return (int64_t)((uint64_t)lo + z % span);
}

VERI_RT int64_t veri_random(int64_t lo, int64_t hi, const char *loc) {
    if (lo >= hi) veri_trap(loc, "`random(lo, hi)` needs lo < hi");
    VERI_LOCK();
    int64_t r = veri_draw(lo, hi);
    VERI_UNLOCK();
    return r;
}

VERI_RT int64_t veri_now(void) {
    VERI_LOCK();
    if (veri_clock_mode == 0) {
        uint64_t start;
        veri_clock_mode = veri_env_number("VERI_CLOCK", &start) ? 1 : 2;
        veri_fake_clock = (int64_t)start;
    }
    int64_t t;
    if (veri_clock_mode == 1) {
        t = veri_fake_clock;
        veri_fake_clock = (int64_t)((uint64_t)veri_fake_clock + 1);
    } else {
        struct timespec ts;
        clock_gettime(CLOCK_REALTIME, &ts);
        t = (int64_t)ts.tv_sec * 1000 + ts.tv_nsec / 1000000;
    }
    VERI_UNLOCK();
    return t;
}
