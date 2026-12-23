//! Builds the libraries that Chrome loads.

use std::path::{Path, PathBuf};
use std::{env, fs};

fn main() {
    for folder in ["libva", "nvidia-vaapi-driver", "headers", "src"] {
        println!("cargo:rerun-if-changed={folder}");
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    // Only Linux has NVIDIA's driver in this form.
    if env::var("CARGO_CFG_TARGET_OS").unwrap() != "linux" {
        return;
    }
    let build = Build { out: &out };

    let names = [
        "-DHAVE_SECURE_GETENV",
        "-DSYSCONFDIR=\"/etc\"",
        "-DVA_DRIVERS_PATH=\"/usr/lib64/dri\"",
        "-Wl,-version-script,libva/va/libva.syms",
        "-ldl",
    ];
    build.library("libva.so.2", &sources("libva/va"), &names, &[]);
    let drm = [PathBuf::from("src/va_drm.c")];
    build.library(
        "libva-drm.so.2",
        &drm,
        &["-fvisibility=hidden"],
        &["libva.so.2"],
    );

    // Every computer with NVIDIA's driver has this library, but the one that builds Fae may
    // not. Its name is enough to link.
    build.library("libEGL.so.1", &[], &[], &[]);
    let mut driver = sources("nvidia-vaapi-driver/src");
    driver.extend(sources("nvidia-vaapi-driver/src/direct"));
    driver.push("src/vp9_header.c".into());
    let flags = [
        "-std=gnu11",
        "-fvisibility=hidden",
        "-Invidia-vaapi-driver/nvidia-include",
        "-lm",
        "-ldl",
        "-lpthread",
    ];
    build.library("nvidia_drv_video.so", &driver, &flags, &["libEGL.so.1"]);
}

fn sources(folder: &str) -> Vec<PathBuf> {
    let files = fs::read_dir(folder)
        .unwrap()
        .map(|file| file.unwrap().path());
    let mut files: Vec<_> = files
        .filter(|file| file.extension().is_some_and(|kind| kind == "c"))
        .collect();
    files.sort();
    files
}

struct Build<'a> {
    out: &'a Path,
}

impl Build<'_> {
    /// Builds a shared library that needs `others`, even if it doesn't use them.
    fn library(&self, name: &str, sources: &[PathBuf], flags: &[&str], others: &[&str]) {
        let mut compiler = cc::Build::new()
            .opt_level(2)
            .warnings(false)
            .get_compiler()
            .to_command();
        compiler
            .args([
                "-shared",
                "-fPIC",
                "-w",
                "-Werror=implicit-function-declaration",
                "-D_GNU_SOURCE",
                "-s",
            ])
            .args(["-Ilibva", "-Ilibva/va", "-Iheaders", "-Iheaders/drm"])
            .args(["-xc", "/dev/null", "-xnone"])
            .args(sources)
            .arg("-Wl,--no-as-needed")
            .args(others.iter().map(|other| self.out.join(other)))
            .args(flags)
            .arg(format!("-Wl,-soname,{name}"))
            .arg("-o")
            .arg(self.out.join(name));
        let output = compiler
            .output()
            .unwrap_or_else(|reason| panic!("could not run the C compiler: {reason}"));
        assert!(
            output.status.success(),
            "could not build {name}.\n{}",
            String::from_utf8_lossy(&output.stderr),
        );
    }
}
