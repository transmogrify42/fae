//! Builds the library that GNOME and Xwayland load.

use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=src/wait.c");
    if env::var("CARGO_CFG_TARGET_OS").unwrap() != "linux" {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("wait.so");
    let mut compiler = cc::Build::new().opt_level(2).get_compiler().to_command();
    compiler
        .args([
            "-shared",
            "-fPIC",
            "-Wall",
            "-Werror",
            "-fvisibility=hidden",
            "-s",
        ])
        .args(["src/wait.c", "-ldl", "-o"])
        .arg(&out);
    let output = compiler
        .output()
        .unwrap_or_else(|reason| panic!("could not run the C compiler: {reason}"));
    assert!(
        output.status.success(),
        "could not build the library.\n{}",
        String::from_utf8_lossy(&output.stderr),
    );
}
