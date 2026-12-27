---
title: Building
description: Build, test and package Fae.
---

If you want to change Fae, or try a version that isn't released yet, you can build it from its source code. The result is a single program, `fae`, which contains the app, the server and the page for browsers.

## Building the program

You need the current stable version of [Rust](https://rustup.rs), a compiler for C and C++, and some tools:

| System | Also install |
| --- | --- |
| Debian and Ubuntu | `make cmake nasm perl libxkbcommon-dev` |
| Red Hat, Rocky and Fedora | `make cmake nasm perl libxkbcommon-devel libstdc++-static` |
| macOS | `xcode-select --install`, and `cmake` from [Homebrew](https://brew.sh) |
| Windows | [MSYS2](https://www.msys2.org) with a C compiler, `make`, `cmake`, `nasm` and `perl`, and the Rust toolchain `x86_64-pc-windows-gnu` |

Then get the source code and build it:

```sh
git clone https://github.com/transmogrify42/fae
cd fae
cargo build --release
target/release/fae --help
```

## Running the tests

Run the tests before and after you change something:

```sh
cargo test --workspace
```

Some tests need more, such as a GPU or several servers. They are described in [Testing](/fae/development/testing/).

## Browser client

The page for browsers is written in TypeScript, in the folder `crates/fae-web/page`. You need Node.js only if you change it, because the compiled files are already in the repository. After a change, test and compile it, and commit the compiled files too:

```sh
cd crates/fae-web/page
npm ci
npm test
npm run build
```

## Packages

To install Fae on several computers, make a package:

| Script | Makes | Also needs |
| --- | --- | --- |
| `scripts/package-linux.sh` | Signed packages for Linux, and their repositories | `cargo-deb`, `cargo-generate-rpm`, `cargo-about`, GnuPG, `rpm`, `apt-utils` and `createrepo_c` |
| `scripts/package-mac.sh` | A disk image for macOS | `cargo-about` |
| `scripts/package-windows.sh` | An installer for Windows | `cargo-about`, `wixl` and `msitools` |

Each script explains its options in its first lines.

## Older Linux systems

A program that you build on a new system usually doesn't run on older ones. This command builds one in a container, which runs on Red Hat Enterprise Linux 8 and on all distributions from 2018 or later:

```sh
docker run --rm -v "$PWD:/src:ro" -v "$PWD/dist:/out" rockylinux/rockylinux:8 \
    /src/scripts/build-release.sh /out
```
