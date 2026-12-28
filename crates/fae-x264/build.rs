//! Builds the bundled x264 as a static library.

use std::path::PathBuf;
use std::process::Command;
use std::{env, fs};

fn main() {
    println!("cargo:rerun-if-changed=x264");
    println!("cargo:rerun-if-changed=src/shim.c");
    let source = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("x264");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("x264");
    fs::create_dir_all(&out).unwrap();

    let compiler = cc::Build::new().get_compiler();
    let target = env::var("TARGET").unwrap();
    // Configure scripts have another name for this one.
    let host = match &target[..] {
        "x86_64-pc-windows-gnu" => "x86_64-w64-mingw32",
        target => target,
    };
    let mut configure = Command::new(source.join("configure"));
    configure
        .args(["--enable-static", "--enable-pic", "--bit-depth=8"])
        .args(["--disable-cli", "--disable-opencl", "--disable-interlaced"])
        .arg(format!("--host={host}"))
        .env("CC", compiler.path());
    // The other tools for it have its name in front, except on Windows itself.
    if host != target && target != env::var("HOST").unwrap() {
        configure.arg(format!("--cross-prefix={host}-"));
    }
    run(configure.current_dir(&out), "configure x264");
    // Huge pages are filled as a whole, but x264 leaves much of its memory unused. They took
    // 10 MB more for each video with 1920 x 1080 pixels, and were no faster.
    let settings = out.join("config.h");
    let text = fs::read_to_string(&settings).unwrap();
    fs::write(&settings, text.replace("HAVE_THP 1", "HAVE_THP 0")).unwrap();

    let mut make = Command::new("make");
    make.arg("libx264.a").current_dir(&out);
    // The command-line tool's files are not bundled, so make must not look for them.
    make.args(["SRCCLI=", "SRCCLI_X=", "SRCCHK_X=", "SRCEXAMPLE="]);
    // Cargo's own job limit applies, instead of one that this script picks.
    if let Some(jobs) = env::var_os("CARGO_MAKEFLAGS") {
        make.env("MAKEFLAGS", jobs);
    }
    run(&mut make, "build x264");

    cc::Build::new()
        .file("src/shim.c")
        .include(&source)
        .include(&out)
        .compile("fae_x264_shim");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=x264");
}

fn run(command: &mut Command, task: &str) {
    let output = command
        .output()
        .unwrap_or_else(|reason| panic!("could not {task}: {reason}"));
    assert!(
        output.status.success(),
        "could not {task}. It needs a C compiler, make and, on x86, nasm 2.13 or later.\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}
