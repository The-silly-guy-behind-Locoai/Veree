
/* ---- The host of a native Veree program (crates/veree-codegen-native).
   The generated assembly is the program's WebAssembly module compiled to
   machine code; this file owns its linear memory and provides its
   imports, on top of the C runtime above. */

#include <pthread.h>
#include <sys/mman.h>

extern void veree_enter_main(uint8_t *mem, uint64_t *globals);
extern uint32_t veree_enter_alloc(uint8_t *mem, uint64_t *globals, uint32_t n);
extern const uint8_t veree_data[];
extern const uint32_t veree_data_len, veree_data_base, veree_pages, veree_global_count;
extern const int64_t veree_globals_init[];

/* 4 GiB of address space, as a 32-bit module can reach, plus room for
   access offsets; pages are given memory only when touched. */
#define VEREE_MAX_PAGES 65536u
#define VEREE_RESERVE ((size_t)VEREE_MAX_PAGES * 65536u * 2u)

static uint8_t *veree_mem;
static uint64_t veree_globals[16];
static uint32_t veree_page_count;

static veree_str veree_mem_str(uint32_t p) {
    int32_t len;
    memcpy(&len, veree_mem + p, 4);
    veree_str s = {(const char *)veree_mem + p + 4, len};
    return s;
}

static uint32_t veree_new_str(veree_str s) {
    uint32_t p = veree_enter_alloc(veree_mem, veree_globals, (uint32_t)(4 + s.len));
    int32_t len = (int32_t)s.len;
    memcpy(veree_mem + p, &len, 4);
    memcpy(veree_mem + p + 4, s.ptr, (size_t)s.len);
    return p;
}

static char *veree_mem_cstr(uint32_t p) {
    veree_str s = veree_mem_str(p);
    char *c = veree_alloc(s.len + 1);
    memcpy(c, s.ptr, (size_t)s.len);
    c[s.len] = 0;
    return c;
}

/* The runtime's new strings are copied into the module's memory, so each
   call lets go of those the last one made (`veree_drain`). */

void veree_host_print(uint32_t s) { veree_print_str(veree_mem_str(s)); }

void veree_host_trap(uint32_t loc, uint32_t msg) { veree_trap(veree_mem_cstr(loc), veree_mem_cstr(msg)); }

void veree_host_eprint(uint32_t s) { veree_eprint(veree_mem_str(s)); }

void veree_host_exit(int64_t code, uint32_t loc) { veree_exit(code, veree_mem_cstr(loc)); }

void veree_host_oom(void) {
    fflush(stdout);
    fprintf(stderr, "runtime error: out of memory\n");
    exit(101);
}

uint32_t veree_host_f64_text(double x) {
    char buf[64];
    veree_fmt_f64(buf, x);
    veree_str s = {buf, (int64_t)strlen(buf)};
    return veree_new_str(s);
}

double veree_host_f64_rem(double a, double b) { return fmod(a, b); }

int64_t veree_host_random(int64_t lo, int64_t hi) { return veree_draw(lo, hi); }

int64_t veree_host_now(void) { return veree_now(); }

int64_t veree_host_table_key(void) { return veree_table_key(); }

uint32_t veree_host_read_line(void) {
    veree_drain(0);
    veree_str s;
    return veree_read_line(&s) ? veree_new_str(s) : 0;
}

uint32_t veree_host_escape_html(uint32_t s) {
    veree_drain(0);
    return veree_new_str(veree_escape_html(veree_mem_str(s)));
}

uint32_t veree_host_quote(uint32_t s, uint32_t shell) {
    veree_drain(0);
    veree_str t = veree_mem_str(s);
    return veree_new_str(shell ? veree_quote(t, "'\\''", 4) : veree_quote(t, "''", 2));
}

uint32_t veree_host_check_path(uint32_t s) { return veree_check_path(veree_mem_str(s)); }

uint32_t veree_host_parse_i64(uint32_t s, uint32_t out) {
    int64_t v = 0;
    if (!veree_parse_i64(veree_mem_str(s), &v)) return 0;
    memcpy(veree_mem + out, &v, 8);
    return 1;
}

uint32_t veree_host_memory_size(void) { return veree_page_count; }

uint32_t veree_host_memory_grow(uint32_t n) {
    if (n > VEREE_MAX_PAGES - veree_page_count) return (uint32_t)-1;
    uint32_t old = veree_page_count;
    veree_page_count += n;
    return old;
}

void veree_host_memory_copy(uint32_t dst, uint32_t src, uint32_t n) {
    memmove(veree_mem + dst, veree_mem + src, n);
}

/* Files, programs and the command line, giving whole values in the
   module's layout (veree-codegen-wasm src/layout.rs). */
static uint32_t veree_box(uint32_t n) {
    uint32_t p = veree_enter_alloc(veree_mem, veree_globals, n);
    memset(veree_mem + p, 0, n);
    return p;
}

static uint32_t veree_new_result(uint32_t tag, uint32_t value) {
    uint32_t p = veree_box(16);
    memcpy(veree_mem + p, &tag, 4);
    memcpy(veree_mem + p + 8, &value, 4);
    return p;
}

uint32_t veree_host_program_args(void) {
    int32_t n = veree_argc > 0 ? veree_argc - 1 : 0;
    uint32_t data = veree_box(8 * (uint32_t)(n > 0 ? n : 1));
    for (int32_t i = 0; i < n; i++) {
        uint32_t s = veree_new_str(veree_from_c(veree_argv[i + 1]));
        memcpy(veree_mem + data + 8 * (uint32_t)i, &s, 4);
    }
    uint32_t a = veree_box(16);
    memcpy(veree_mem + a, &n, 4);
    memcpy(veree_mem + a + 4, &n, 4);
    memcpy(veree_mem + a + 8, &data, 4);
    return a;
}

uint32_t veree_host_read_file(uint32_t path) {
    veree_drain(0);
    veree_str t;
    bool ok = veree_read_file(veree_mem_str(path), &t);
    return veree_new_result(ok ? 0 : 1, veree_new_str(t));
}

uint32_t veree_host_exchange(uint32_t address, uint32_t data) {
    veree_drain(0);
    veree_str t;
    bool ok = veree_exchange(veree_mem_str(address), veree_mem_str(data), &t);
    return veree_new_result(ok ? 0 : 1, veree_new_str(t));
}

uint32_t veree_host_exchange_tls(uint32_t address, uint32_t data) {
    veree_drain(0);
    veree_str t;
    bool ok = veree_exchange_tls(veree_mem_str(address), veree_mem_str(data), &t);
    return veree_new_result(ok ? 0 : 1, veree_new_str(t));
}

static uint32_t veree_new_number(int64_t n) {
    uint32_t p = veree_new_result(0, 0);
    memcpy(veree_mem + p + 8, &n, 8);
    return p;
}

uint32_t veree_host_open_port(uint32_t address) {
    veree_drain(0);
    int64_t n;
    veree_str e;
    if (veree_open_port(veree_mem_str(address), &n, &e)) return veree_new_number(n);
    return veree_new_result(1, veree_new_str(e));
}

uint32_t veree_host_open_port_tls(uint32_t address, uint32_t cert, uint32_t key) {
    veree_drain(0);
    int64_t n;
    veree_str e;
    if (veree_open_port_tls(veree_mem_str(address), veree_mem_str(cert), veree_mem_str(key), &n, &e))
        return veree_new_number(n);
    return veree_new_result(1, veree_new_str(e));
}

uint32_t veree_host_next_request(int64_t port) {
    veree_drain(0);
    int64_t n;
    veree_str e;
    if (veree_next_request(port, &n, &e)) return veree_new_number(n);
    return veree_new_result(1, veree_new_str(e));
}

uint32_t veree_host_read_request(int64_t conn) {
    veree_drain(0);
    return veree_new_str(veree_read_request(conn));
}

uint32_t veree_host_send_reply(int64_t conn, uint32_t text) {
    veree_drain(0);
    veree_str e;
    if (veree_send_reply(conn, veree_mem_str(text), &e)) return veree_new_result(0, 0);
    return veree_new_result(1, veree_new_str(e));
}

uint32_t veree_host_write_file(uint32_t path, uint32_t text) {
    veree_drain(0);
    veree_str e;
    if (veree_write_file(veree_mem_str(path), veree_mem_str(text), &e)) return veree_new_result(0, 0);
    return veree_new_result(1, veree_new_str(e));
}

uint32_t veree_host_run_program(uint32_t name, uint32_t list, uint32_t input) {
    int32_t n, data;
    memcpy(&n, veree_mem + list, 4);
    memcpy(&data, veree_mem + list + 8, 4);
    veree_str *words = veree_alloc(((int64_t)n + 1) * (int64_t)sizeof(veree_str));
    for (int32_t i = 0; i < n; i++) {
        uint32_t s;
        memcpy(&s, veree_mem + (uint32_t)data + 8 * (uint32_t)i, 4);
        words[i] = veree_mem_str(s);
    }
    veree_drain(0);
    int64_t code = 0;
    veree_str out, err;
    if (!veree_run_program(veree_mem_str(name), words, n, veree_mem_str(input), &code, &out, &err))
        return veree_new_result(1, veree_new_str(err));
    uint32_t o = veree_new_str(out), e = veree_new_str(err);
    uint32_t exit = veree_box(24);
    memcpy(veree_mem + exit, &code, 8);
    memcpy(veree_mem + exit + 8, &o, 4);
    memcpy(veree_mem + exit + 16, &e, 4);
    return veree_new_result(0, exit);
}

static void *veree_run(void *arg) {
    (void)arg;
    veree_enter_main(veree_mem, veree_globals);
    return NULL;
}

int main(int argc, char **argv) {
    veree_argc = argc;
    veree_argv = argv;
    veree_mem = mmap(NULL, VEREE_RESERVE, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON | MAP_NORESERVE, -1, 0);
    if (veree_mem == MAP_FAILED) veree_host_oom();
    memcpy(veree_mem + veree_data_base, veree_data, veree_data_len);
    for (uint32_t i = 0; i < veree_global_count && i < 16; i++) veree_globals[i] = (uint64_t)veree_globals_init[i];
    veree_page_count = veree_pages;
    /* A large stack, so 10000 nested calls fit. */
    pthread_attr_t attr;
    pthread_attr_init(&attr);
    pthread_attr_setstacksize(&attr, (size_t)1 << 30);
    pthread_t thread;
    if (pthread_create(&thread, &attr, veree_run, NULL) != 0) veree_host_oom();
    pthread_join(thread, NULL);
    fflush(stdout);
    return 0;
}
