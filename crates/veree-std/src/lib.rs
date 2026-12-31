//! The standard library: modules written in Veree and built into the
//! compiler. `use std.text` loads std/text.vr from here, whatever folder
//! the program is in. Each module is checked, tested and (at `@level
//! proved`) proved like any other file; see crates/veree-cli/tests.

/// Every module, by path, with its source.
pub const MODULES: &[(&str, &str)] = &[
    ("std.collections", include_str!("../std/collections.vr")),
    (
        "std.collections_table",
        include_str!("../std/collections_table.vr"),
    ),
    ("std.crypto", include_str!("../std/crypto.vr")),
    ("std.crypto_aead", include_str!("../std/crypto_aead.vr")),
    ("std.crypto_bits", include_str!("../std/crypto_bits.vr")),
    ("std.crypto_chacha", include_str!("../std/crypto_chacha.vr")),
    (
        "std.crypto_encoding",
        include_str!("../std/crypto_encoding.vr"),
    ),
    (
        "std.crypto_poly1305",
        include_str!("../std/crypto_poly1305.vr"),
    ),
    ("std.crypto_sha256", include_str!("../std/crypto_sha256.vr")),
    ("std.http", include_str!("../std/http.vr")),
    ("std.json", include_str!("../std/json.vr")),
    ("std.json_number", include_str!("../std/json_number.vr")),
    ("std.json_text", include_str!("../std/json_text.vr")),
    ("std.markdown", include_str!("../std/markdown.vr")),
    (
        "std.markdown_blocks",
        include_str!("../std/markdown_blocks.vr"),
    ),
    (
        "std.markdown_inline",
        include_str!("../std/markdown_inline.vr"),
    ),
    (
        "std.markdown_lines",
        include_str!("../std/markdown_lines.vr"),
    ),
    (
        "std.markdown_links",
        include_str!("../std/markdown_links.vr"),
    ),
    ("std.markdown_text", include_str!("../std/markdown_text.vr")),
    ("std.math", include_str!("../std/math.vr")),
    ("std.python", include_str!("../std/python.vr")),
    ("std.regex", include_str!("../std/regex.vr")),
    ("std.regex_class", include_str!("../std/regex_class.vr")),
    ("std.regex_code", include_str!("../std/regex_code.vr")),
    ("std.regex_parse", include_str!("../std/regex_parse.vr")),
    ("std.regex_repeat", include_str!("../std/regex_repeat.vr")),
    ("std.regex_scan", include_str!("../std/regex_scan.vr")),
    ("std.regex_state", include_str!("../std/regex_state.vr")),
    ("std.regex_vm", include_str!("../std/regex_vm.vr")),
    ("std.sort", include_str!("../std/sort.vr")),
    ("std.sql", include_str!("../std/sql.vr")),
    ("std.sql_big", include_str!("../std/sql_big.vr")),
    ("std.sql_float", include_str!("../std/sql_float.vr")),
    ("std.sql_read", include_str!("../std/sql_read.vr")),
    ("std.sql_write", include_str!("../std/sql_write.vr")),
    ("std.text", include_str!("../std/text.vr")),
    ("std.web_forms", include_str!("../std/web_forms.vr")),
    ("std.web_router", include_str!("../std/web_router.vr")),
    ("std.web_session", include_str!("../std/web_session.vr")),
    ("std.web_page", include_str!("../std/web_page.vr")),
    ("std.web_input", include_str!("../std/web_input.vr")),
    ("std.web", include_str!("../std/web.vr")),
    ("std.web_app", include_str!("../std/web_app.vr")),
    ("std.web_data", include_str!("../std/web_data.vr")),
    ("std.web_rows", include_str!("../std/web_rows.vr")),
    ("std.web_static", include_str!("../std/web_static.vr")),
];

/// What a program built for WASI is given besides the system's calls (see
/// veree-codegen-wasm src/wasi.rs): a module of its own, which programs do
/// not `use`.
pub const WASI_HOST: &str = include_str!("../std/wasi_host.vr");

/// The source of module `path` (`std.text`), if the library has it.
pub fn source(path: &str) -> Option<&'static str> {
    MODULES.iter().find(|(p, _)| *p == path).map(|(_, s)| *s)
}

/// The file name errors show for module `path`: `std/text.vr`.
pub fn file_name(path: &str) -> String {
    format!("{}.vr", path.replace('.', "/"))
}

/// The modules' paths, for messages.
pub fn paths() -> Vec<&'static str> {
    MODULES.iter().map(|(p, _)| *p).collect()
}
