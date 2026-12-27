---
title: Releasing
description: Build, sign, test and publish packages and this documentation.
---

This page is for the maintainers of Fae. For a new version, you build and sign the packages for each system, and then publish them together with this documentation.

## Creating the signing key

You do this only once. Computers install an update only if it is signed with this key, so whoever has the key can send updates to everyone. Create it on a computer that only you use, and keep a copy offline:

```sh
gpg --quick-gen-key "Fae packages" rsa4096 sign 5y
gpg --armor --export "Fae packages" > docs/site/public/fae.asc
```

Commit the file `fae.asc`. It is the public part of the key, which people download when they install Fae.

## Building the packages

Set `version` in `Cargo.toml`, run `cargo check` to update `Cargo.lock`, and commit both. Then build from a clean checkout of this commit.

### Linux

Build the program, test the packages, and sign them:

```sh
mkdir -p dist
docker run --rm -v "$PWD:/src:ro" -v "$PWD/dist:/out" rockylinux/rockylinux:8 \
    /src/scripts/build-release.sh /out
scripts/test-packages.sh dist
scripts/package-linux.sh dist "Fae packages" \
    https://github.com/transmogrify42/fae/releases/download/v1.0.0
```

### macOS

You need a Mac and an Apple Developer ID:

```sh
scripts/package-mac.sh dist "Developer ID Application: NAME (TEAM)" PROFILE
```

### Windows

Build on Windows, or on Linux with MinGW-w64:

```sh
cargo build --release --locked -p fae-cli --target x86_64-pc-windows-gnu
cp target/x86_64-pc-windows-gnu/release/fae.exe dist/
scripts/package-windows.sh dist
```

On Linux, use the version of MinGW-w64 with POSIX threads, and run this before the build:

```sh
export CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc-posix
export CXX_x86_64_pc_windows_gnu=x86_64-w64-mingw32-g++-posix
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc-posix
```

Sign `fae.exe` before you make the installer, and then sign the installer too. Otherwise, Windows shows a warning when people open them.

## Publishing

Before the first release, remove the note about it from the [installation page](/fae/start/install/).

1. Create a release on GitHub. Its tag has to be the same as in the address above, such as `v1.0.0`. Upload everything in `dist/linux`, `Fae.dmg` and `Fae.msi`.
2. On the same day, publish this documentation. It contains the package lists for `dnf`, while `apt` uses those in the release:

   ```sh
   scripts/publish-docs.sh
   ```

The script saves the pages in the branch `gh-pages`. Before the first time, choose this branch and the folder `/ (root)` in the repository's settings, under **Pages**.
