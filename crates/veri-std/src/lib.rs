//! The standard library: modules written in Veri and built into the
//! compiler. `use std.text` loads std/text.vr from here, whatever folder
//! the program is in. Each module is checked, tested and (at `@level
//! proved`) proved like any other file; see crates/veri-cli/tests.

/// Every module, by path, with its source.
pub const MODULES: &[(&str, &str)] = &[
    ("std.collections", include_str!("../std/collections.vr")),
    ("std.http", include_str!("../std/http.vr")),
    ("std.math", include_str!("../std/math.vr")),
    ("std.text", include_str!("../std/text.vr")),
];

/// What a program built for WASI is given besides the system's calls (see
/// veri-codegen-wasm src/wasi.rs): a module of its own, which programs do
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
