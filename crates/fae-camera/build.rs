//! Builds the library that programs in the desktop load.

use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=src/camera.c");
    if env::var("CARGO_CFG_TARGET_OS").unwrap() != "linux" {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("camera.so");
    let mut compiler = cc::Build::new().opt_level(2).get_compiler().to_command();
    compiler
        .args(["-shared", "-fPIC", "-std=gnu11", "-Wall", "-s"])
        .args(["-fvisibility=hidden", "-U_FORTIFY_SOURCE", "src/camera.c"])
        .args(["-ldl", "-o"])
        .arg(out);
    let status = compiler.status().expect("could not run the C compiler");
    assert!(status.success(), "could not build the camera's library");
}
