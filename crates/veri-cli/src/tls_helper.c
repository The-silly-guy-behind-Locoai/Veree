
/* ---- The interpreter's `exchange_tls`: `tls HOST:PORT`, what to send on
   the input, the reply or the message of the failure on the output. */
int main(int argc, char **argv) {
    if (argc != 2) return 2;
    veri_sb sb = {0};
    char buf[16384];
    size_t n;
    while ((n = fread(buf, 1, sizeof buf, stdin)) > 0) veri_sb_push(&sb, buf, (int64_t)n);
    veri_str out;
    bool ok = veri_exchange_tls(veri_from_c(argv[1]), veri_sb_done(&sb), &out);
    fwrite(out.ptr, 1, (size_t)out.len, stdout);
    return ok ? 0 : 1;
}
