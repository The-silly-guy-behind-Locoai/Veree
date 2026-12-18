
/* ---- The host of a native Veri program (crates/veri-codegen-native).
   The generated assembly is the program's WebAssembly module compiled to
   machine code; this file owns its linear memory and provides its
   imports, on top of the C runtime above. */

#include <pthread.h>
#include <sys/mman.h>

extern void veri_enter_main(uint8_t *mem, uint64_t *globals);
extern uint32_t veri_enter_alloc(uint8_t *mem, uint64_t *globals, uint32_t n);
extern const uint8_t veri_data[];
extern const uint32_t veri_data_len, veri_data_base, veri_pages, veri_global_count;
extern const int64_t veri_globals_init[];

/* 4 GiB of address space, as a 32-bit module can reach, plus room for
   access offsets; pages are given memory only when touched. */
#define VERI_MAX_PAGES 65536u
#define VERI_RESERVE ((size_t)VERI_MAX_PAGES * 65536u * 2u)

static uint8_t *veri_mem;
static uint64_t veri_globals[16];
static uint32_t veri_page_count;

static veri_str veri_mem_str(uint32_t p) {
    int32_t len;
    memcpy(&len, veri_mem + p, 4);
    veri_str s = {(const char *)veri_mem + p + 4, len};
    return s;
}

static uint32_t veri_new_str(veri_str s) {
    uint32_t p = veri_enter_alloc(veri_mem, veri_globals, (uint32_t)(4 + s.len));
    int32_t len = (int32_t)s.len;
    memcpy(veri_mem + p, &len, 4);
    memcpy(veri_mem + p + 4, s.ptr, (size_t)s.len);
    return p;
}

static char *veri_mem_cstr(uint32_t p) {
    veri_str s = veri_mem_str(p);
    char *c = veri_alloc(s.len + 1);
    memcpy(c, s.ptr, (size_t)s.len);
    c[s.len] = 0;
    return c;
}

void veri_host_print(uint32_t s) { veri_print_str(veri_mem_str(s)); }

void veri_host_trap(uint32_t loc, uint32_t msg) { veri_trap(veri_mem_cstr(loc), veri_mem_cstr(msg)); }

void veri_host_oom(void) {
    fflush(stdout);
    fprintf(stderr, "runtime error: out of memory\n");
    exit(101);
}

uint32_t veri_host_f64_text(double x) {
    char buf[64];
    veri_fmt_f64(buf, x);
    veri_str s = {buf, (int64_t)strlen(buf)};
    return veri_new_str(s);
}

double veri_host_f64_rem(double a, double b) { return fmod(a, b); }

int64_t veri_host_random(int64_t lo, int64_t hi) { return veri_draw(lo, hi); }

int64_t veri_host_now(void) { return veri_now(); }

uint32_t veri_host_read_line(void) {
    veri_str s;
    return veri_read_line(&s) ? veri_new_str(s) : 0;
}

uint32_t veri_host_escape_html(uint32_t s) { return veri_new_str(veri_escape_html(veri_mem_str(s))); }

uint32_t veri_host_quote(uint32_t s, uint32_t shell) {
    veri_str t = veri_mem_str(s);
    return veri_new_str(shell ? veri_quote(t, "'\\''", 4) : veri_quote(t, "''", 2));
}

uint32_t veri_host_check_path(uint32_t s) { return veri_check_path(veri_mem_str(s)); }

uint32_t veri_host_parse_i64(uint32_t s, uint32_t out) {
    int64_t v = 0;
    if (!veri_parse_i64(veri_mem_str(s), &v)) return 0;
    memcpy(veri_mem + out, &v, 8);
    return 1;
}

uint32_t veri_host_memory_size(void) { return veri_page_count; }

uint32_t veri_host_memory_grow(uint32_t n) {
    if (n > VERI_MAX_PAGES - veri_page_count) return (uint32_t)-1;
    uint32_t old = veri_page_count;
    veri_page_count += n;
    return old;
}

void veri_host_memory_copy(uint32_t dst, uint32_t src, uint32_t n) {
    memmove(veri_mem + dst, veri_mem + src, n);
}

static void *veri_run(void *arg) {
    (void)arg;
    veri_enter_main(veri_mem, veri_globals);
    return NULL;
}

int main(void) {
    veri_mem = mmap(NULL, VERI_RESERVE, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON | MAP_NORESERVE, -1, 0);
    if (veri_mem == MAP_FAILED) veri_host_oom();
    memcpy(veri_mem + veri_data_base, veri_data, veri_data_len);
    for (uint32_t i = 0; i < veri_global_count && i < 16; i++) veri_globals[i] = (uint64_t)veri_globals_init[i];
    veri_page_count = veri_pages;
    /* A large stack, so 10000 nested calls fit. */
    pthread_attr_t attr;
    pthread_attr_init(&attr);
    pthread_attr_setstacksize(&attr, (size_t)1 << 30);
    pthread_t thread;
    if (pthread_create(&thread, &attr, veri_run, NULL) != 0) veri_host_oom();
    pthread_join(thread, NULL);
    fflush(stdout);
    return 0;
}
