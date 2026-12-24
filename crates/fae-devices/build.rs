//! Builds the library that programs in the desktop load.

use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=src");
    if env::var("CARGO_CFG_TARGET_OS").unwrap() != "linux" {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("devices.so");
    let mut compiler = cc::Build::new().opt_level(2).get_compiler().to_command();
    compiler
        .args(["-shared", "-fPIC", "-std=gnu11", "-Wall", "-s"])
        .args(["-fvisibility=hidden", "-U_FORTIFY_SOURCE"])
        .args([
            "src/devices.c",
            "src/camera.c",
            "src/gamepad.c",
            "src/key.c",
            "src/serial.c",
            "src/usb.c",
            "src/udev.c",
        ])
        // Without this, a missing part would only show in every program of the desktop.
        .args(["-ldl", "-Wl,--no-undefined", "-o"])
        .arg(out);
    let status = compiler.status().expect("could not run the C compiler");
    assert!(status.success(), "could not build the library");
}
