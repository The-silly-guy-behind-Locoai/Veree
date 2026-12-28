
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

/* The runtime's new strings are copied into the module's memory, so each
   call lets go of those the last one made (`veri_drain`). */

void veri_host_print(uint32_t s) { veri_print_str(veri_mem_str(s)); }

void veri_host_trap(uint32_t loc, uint32_t msg) { veri_trap(veri_mem_cstr(loc), veri_mem_cstr(msg)); }

void veri_host_eprint(uint32_t s) { veri_eprint(veri_mem_str(s)); }

void veri_host_exit(int64_t code, uint32_t loc) { veri_exit(code, veri_mem_cstr(loc)); }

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
    veri_drain(0);
    veri_str s;
    return veri_read_line(&s) ? veri_new_str(s) : 0;
}

uint32_t veri_host_escape_html(uint32_t s) {
    veri_drain(0);
    return veri_new_str(veri_escape_html(veri_mem_str(s)));
}

uint32_t veri_host_quote(uint32_t s, uint32_t shell) {
    veri_drain(0);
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

/* Files, programs and the command line, giving whole values in the
   module's layout (veri-codegen-wasm src/layout.rs). */
static uint32_t veri_box(uint32_t n) {
    uint32_t p = veri_enter_alloc(veri_mem, veri_globals, n);
    memset(veri_mem + p, 0, n);
    return p;
}

static uint32_t veri_new_result(uint32_t tag, uint32_t value) {
    uint32_t p = veri_box(16);
    memcpy(veri_mem + p, &tag, 4);
    memcpy(veri_mem + p + 8, &value, 4);
    return p;
}

uint32_t veri_host_program_args(void) {
    int32_t n = veri_argc > 0 ? veri_argc - 1 : 0;
    uint32_t data = veri_box(8 * (uint32_t)(n > 0 ? n : 1));
    for (int32_t i = 0; i < n; i++) {
        uint32_t s = veri_new_str(veri_from_c(veri_argv[i + 1]));
        memcpy(veri_mem + data + 8 * (uint32_t)i, &s, 4);
    }
    uint32_t a = veri_box(16);
    memcpy(veri_mem + a, &n, 4);
    memcpy(veri_mem + a + 4, &n, 4);
    memcpy(veri_mem + a + 8, &data, 4);
    return a;
}

uint32_t veri_host_read_file(uint32_t path) {
    veri_drain(0);
    veri_str t;
    bool ok = veri_read_file(veri_mem_str(path), &t);
    return veri_new_result(ok ? 0 : 1, veri_new_str(t));
}

uint32_t veri_host_exchange(uint32_t address, uint32_t data) {
    veri_drain(0);
    veri_str t;
    bool ok = veri_exchange(veri_mem_str(address), veri_mem_str(data), &t);
    return veri_new_result(ok ? 0 : 1, veri_new_str(t));
}

uint32_t veri_host_exchange_tls(uint32_t address, uint32_t data) {
    veri_drain(0);
    veri_str t;
    bool ok = veri_exchange_tls(veri_mem_str(address), veri_mem_str(data), &t);
    return veri_new_result(ok ? 0 : 1, veri_new_str(t));
}

static uint32_t veri_new_number(int64_t n) {
    uint32_t p = veri_new_result(0, 0);
    memcpy(veri_mem + p + 8, &n, 8);
    return p;
}

uint32_t veri_host_open_port(uint32_t address) {
    veri_drain(0);
    int64_t n;
    veri_str e;
    if (veri_open_port(veri_mem_str(address), &n, &e)) return veri_new_number(n);
    return veri_new_result(1, veri_new_str(e));
}

uint32_t veri_host_open_port_tls(uint32_t address, uint32_t cert, uint32_t key) {
    veri_drain(0);
    int64_t n;
    veri_str e;
    if (veri_open_port_tls(veri_mem_str(address), veri_mem_str(cert), veri_mem_str(key), &n, &e))
        return veri_new_number(n);
    return veri_new_result(1, veri_new_str(e));
}

uint32_t veri_host_next_request(int64_t port) {
    veri_drain(0);
    int64_t n;
    veri_str e;
    if (veri_next_request(port, &n, &e)) return veri_new_number(n);
    return veri_new_result(1, veri_new_str(e));
}

uint32_t veri_host_read_request(int64_t conn) {
    veri_drain(0);
    return veri_new_str(veri_read_request(conn));
}

uint32_t veri_host_send_reply(int64_t conn, uint32_t text) {
    veri_drain(0);
    veri_str e;
    if (veri_send_reply(conn, veri_mem_str(text), &e)) return veri_new_result(0, 0);
    return veri_new_result(1, veri_new_str(e));
}

uint32_t veri_host_write_file(uint32_t path, uint32_t text) {
    veri_drain(0);
    veri_str e;
    if (veri_write_file(veri_mem_str(path), veri_mem_str(text), &e)) return veri_new_result(0, 0);
    return veri_new_result(1, veri_new_str(e));
}

uint32_t veri_host_run_program(uint32_t name, uint32_t list, uint32_t input) {
    int32_t n, data;
    memcpy(&n, veri_mem + list, 4);
    memcpy(&data, veri_mem + list + 8, 4);
    veri_str *words = veri_alloc(((int64_t)n + 1) * (int64_t)sizeof(veri_str));
    for (int32_t i = 0; i < n; i++) {
        uint32_t s;
        memcpy(&s, veri_mem + (uint32_t)data + 8 * (uint32_t)i, 4);
        words[i] = veri_mem_str(s);
    }
    veri_drain(0);
    int64_t code = 0;
    veri_str out, err;
    if (!veri_run_program(veri_mem_str(name), words, n, veri_mem_str(input), &code, &out, &err))
        return veri_new_result(1, veri_new_str(err));
    uint32_t o = veri_new_str(out), e = veri_new_str(err);
    uint32_t exit = veri_box(24);
    memcpy(veri_mem + exit, &code, 8);
    memcpy(veri_mem + exit + 8, &o, 4);
    memcpy(veri_mem + exit + 16, &e, 4);
    return veri_new_result(0, exit);
}

static void *veri_run(void *arg) {
    (void)arg;
    veri_enter_main(veri_mem, veri_globals);
    return NULL;
}

int main(int argc, char **argv) {
    veri_argc = argc;
    veri_argv = argv;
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
