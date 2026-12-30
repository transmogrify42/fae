//! Builds the libraries that GNOME and Xwayland load.

use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=src");
    if env::var("CARGO_CFG_TARGET_OS").unwrap() != "linux" {
        return;
    }
    build("fences");
    build("pixmaps");
}

fn build(name: &str) {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join(format!("{name}.so"));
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
        .arg(format!("src/{name}.c"))
        .args(["-ldl", "-Wl,--no-undefined", "-o"])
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
