//! The C backend frees arrays (veri-codegen-c src/drops.rs): what the
//! programs in tests/golden/free do is in free/mod.rs.

#[path = "free/mod.rs"]
mod free;

use std::path::Path;

#[test]
fn freed_arrays_are_not_used_again() {
    let veri = Path::new(env!("CARGO_BIN_EXE_veri"));
    for (name, printed) in free::check_uses(veri, "free") {
        insta::assert_snapshot!(format!("free_{name}"), printed);
    }
}

#[test]
fn every_array_is_freed() {
    free::check_leaks(Path::new(env!("CARGO_BIN_EXE_veri")), "free");
}

#[test]
fn secrets_are_wiped() {
    free::wipe::check(Path::new(env!("CARGO_BIN_EXE_veri")), "free");
}
