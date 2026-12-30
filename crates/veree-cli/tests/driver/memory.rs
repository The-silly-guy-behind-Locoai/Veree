//! The C the driver in Veree writes frees arrays too (selfhost/emit/drops.vr).

#[path = "../free/mod.rs"]
mod free;

#[test]
fn driver_frees_arrays_once() {
    free::check_uses(crate::driver(), "driver/free");
}

#[test]
fn driver_frees_every_array() {
    free::check_leaks(crate::driver(), "driver/free");
}

#[test]
fn driver_wipes_secrets() {
    free::wipe::check(crate::driver(), "driver/free");
}
