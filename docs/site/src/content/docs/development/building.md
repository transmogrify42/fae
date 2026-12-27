---
title: Building
description: Build, test and package Fae.
---

This page is for people who want to change Fae, or to use it before there is a release. It shows how to build the `fae` program from its source code, run the tests and
make packages.

You need a current stable [Rust toolchain](https://rustup.rs) and a C and C++ compiler.

| System | Also install |
| --- | --- |
| Debian and Ubuntu | `make cmake nasm perl libxkbcommon-dev` |
| Red Hat, Rocky and Fedora | `make cmake nasm perl libxkbcommon-devel libstdc++-static` |
| macOS | `xcode-select --install`, and `cmake` from [Homebrew](https://brew.sh) |
| Windows | [MSYS2](https://www.msys2.org) with a C compiler, `make`, `cmake`, `nasm` and `perl`, and the Rust toolchain `x86_64-pc-windows-gnu` |

```sh
git clone https://github.com/transmogrify42/fae
cd fae
cargo build --release
target/release/fae --help
```

## Test

```sh
cargo test --workspace
```

## The browser client

The client in `crates/fae-web/page` is written in TypeScript. Its compiled files are in the repository, so building Fae doesn't
need Node.js. After you change the client, run:

```sh
cd crates/fae-web/page
npm ci
npm test
npm run build
```

## Packages

| Script | Makes | Also needs |
| --- | --- | --- |
| `scripts/package-linux.sh` | Signed packages for Linux, and their repositories | `cargo-deb`, `cargo-generate-rpm`, `cargo-about`, GnuPG, `rpm`, `apt-utils` and `createrepo_c` |
| `scripts/package-mac.sh` | A disk image for macOS | `cargo-about` |
| `scripts/package-windows.sh` | An installer for Windows | `cargo-about`, `wixl` and `msitools` |

Each script explains its options in its first lines.

## A program for older systems

This builds one file that runs on Red Hat Enterprise Linux 8 and later, and on other distributions from 2018 or later:

```sh
docker run --rm -v "$PWD:/src:ro" -v "$PWD/dist:/out" rockylinux/rockylinux:8 \
    /src/scripts/build-release.sh /out
```
