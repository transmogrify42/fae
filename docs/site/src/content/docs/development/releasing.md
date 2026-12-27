---
title: Releasing
description: Build, sign, test and publish packages and this documentation.
---

This page is for the people who publish Fae. It goes through a release in order: building the packages, signing and testing them, and publishing them together
with this documentation. Making the signing key comes first, and you do that only once.

## Once: a key for the Linux packages

Make the key on a computer that only you use, and keep a copy of it offline. Whoever has it can sign updates for everyone.

```sh
gpg --quick-gen-key "Fae packages" rsa4096 sign 5y
gpg --armor --export "Fae packages" > docs/site/public/fae.asc
```

Commit `fae.asc`. The installation instructions load it from this documentation.

## Build

Set `version` in `Cargo.toml` and run `cargo check`, so that `Cargo.lock` has it too. Then build from a clean checkout of that
commit. On Linux, for Linux:

```sh
mkdir -p dist
docker run --rm -v "$PWD:/src:ro" -v "$PWD/dist:/out" rockylinux/rockylinux:8 \
    /src/scripts/build-release.sh /out
scripts/test-packages.sh dist
scripts/package-linux.sh dist "Fae packages" \
    https://github.com/transmogrify42/fae/releases/download/v1.0.0
```

On a Mac, with an Apple Developer ID:

```sh
scripts/package-mac.sh dist "Developer ID Application: NAME (TEAM)" PROFILE
```

On Windows, or on Linux with MinGW-w64:

```sh
cargo build --release --locked -p fae-cli --target x86_64-pc-windows-gnu
cp target/x86_64-pc-windows-gnu/release/fae.exe dist/
scripts/package-windows.sh dist
```

On Linux, use the variant of MinGW-w64 with POSIX threads, and set this first:

```sh
export CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc-posix
export CXX_x86_64_pc_windows_gnu=x86_64-w64-mingw32-g++-posix
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc-posix
```

Sign `fae.exe` before you make the installer, and then the installer. Without that, Windows warns people about both.

## Publish

Before the first release, remove the note about it from the [installation page](/fae/start/install/).

1. Make a release on GitHub with the tag that the address above has. Upload everything in `dist/linux`, `Fae.dmg` and `Fae.msi`.
2. Publish this documentation, with the lists for `dnf`, which point to the release:

   ```sh
   scripts/publish-docs.sh
   ```

The script puts the pages on the branch `gh-pages`. In the repository's settings, under **Pages**, that branch and its folder
`/ (root)` have to be chosen once.

`apt` reads its lists from the latest release, and `dnf` from this documentation. So publish both on the same day.
