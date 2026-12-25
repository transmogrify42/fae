#!/bin/bash
# Builds and tests Fae on Rocky Linux 8. Run it from the repository:
#
#   docker run --rm -v "$PWD:/src:ro" rockylinux/rockylinux:8 /src/scripts/test-rocky8.sh
#
# The tests run twice: without EGL and VA-API installed, then with them.
set -euo pipefail
cd "$(dirname "$0")/.."

dnf -y --setopt=install_weak_deps=False --enablerepo=powertools install \
    gcc gcc-c++ libstdc++-static make cmake nasm perl-interpreter libxkbcommon-devel
if ! command -v cargo; then
    curl --proto '=https' --tlsv1.2 -sSfo /tmp/rustup-init \
        https://static.rust-lang.org/rustup/dist/x86_64-unknown-linux-gnu/rustup-init
    chmod +x /tmp/rustup-init
    /tmp/rustup-init -y --profile minimal --default-toolchain stable
    export PATH="$HOME/.cargo/bin:$PATH"
fi
# The source may be mounted read-only.
export CARGO_TARGET_DIR=/tmp/fae-target

echo "== Without graphics or video libraries"
cargo build --workspace --all-targets --locked
cargo test --workspace --locked
"$CARGO_TARGET_DIR/debug/fae" probe

echo "== The GPU check script with RHEL 8's own Python"
/usr/libexec/platform-python scripts/check-encoders.py --help >/dev/null

echo "== With Mesa and libva"
dnf -y --setopt=install_weak_deps=False install \
    mesa-libEGL mesa-libGLES mesa-dri-drivers libva xorg-x11-server-Xwayland dbus-daemon
cargo test --workspace --locked
# Mesa's software renderer must be found and called software.
cargo test -p fae-server --locked asking_the_installed_egl -- --nocapture | tee /tmp/egl.txt
grep -q 'Software { renderer: "llvmpipe' /tmp/egl.txt
"$CARGO_TARGET_DIR/debug/fae" probe

echo "== A desktop"
"$CARGO_TARGET_DIR/debug/fae" start 5 -- sleep 60
"$CARGO_TARGET_DIR/debug/fae" list | grep '^:5 '
"$CARGO_TARGET_DIR/debug/fae" stop 5
