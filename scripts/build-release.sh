#!/bin/bash
# Builds `fae` as one file that runs on RHEL 8 and every later Linux. Run it from the
# repository:
#
#   docker run --rm -v "$PWD:/src:ro" -v "$PWD/dist:/out" rockylinux/rockylinux:8 \
#       /src/scripts/build-release.sh /out
#
# It has to run on Rocky Linux 8, because programs also run with newer C libraries than the
# one they were built with, but not with older ones. From the computer, `fae` needs only the
# C and C++ libraries. It finds Xwayland, graphics drivers and a desktop when it starts one.
set -euo pipefail
out=$(realpath "${1:?where to put it}")
cd "$(dirname "$0")/.."

dnf -y --setopt=install_weak_deps=False --enablerepo=powertools install \
    gcc gcc-c++ libstdc++-static make cmake nasm perl-interpreter bison meson
if ! command -v cargo; then
    curl --proto '=https' --tlsv1.2 -sSfo /tmp/rustup-init \
        https://static.rust-lang.org/rustup/dist/x86_64-unknown-linux-gnu/rustup-init
    chmod +x /tmp/rustup-init
    /tmp/rustup-init -y --profile minimal --default-toolchain stable
    export PATH="$HOME/.cargo/bin:$PATH"
fi

# A computer without a desktop may not have libxkbcommon, so it becomes part of `fae`. The
# keyboard layouts themselves come with Xwayland.
version=1.7.0
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
curl --proto '=https' -sSfLo "$work/xkb.tar.gz" \
    "https://github.com/xkbcommon/libxkbcommon/archive/refs/tags/xkbcommon-$version.tar.gz"
echo "20d5e40dabd927f7a7f4342bebb1e8c7a59241283c978b800ae3bf60394eabc4  $work/xkb.tar.gz" | sha256sum -c
tar -xzf "$work/xkb.tar.gz" -C "$work"
meson setup "$work/built" "$work/libxkbcommon-xkbcommon-$version" \
    --buildtype=release --default-library=static -Db_staticpic=true \
    -Denable-x11=false -Denable-wayland=false -Denable-docs=false \
    -Denable-tools=false -Denable-xkbregistry=false \
    -Dxkb-config-root=/usr/share/X11/xkb -Dx-locale-root=/usr/share/X11/locale
ninja -C "$work/built" libxkbcommon.a
mkdir "$work/libraries"
cp "$work/built/libxkbcommon.a" "$work/libraries/"

export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/tmp/fae-release}
export RUSTFLAGS="-L native=$work/libraries"
cargo build --release --locked -p fae-cli
strip -o "$out/fae" "$CARGO_TARGET_DIR/release/fae"
chmod 755 "$out/fae"

echo "== What it needs from the computer"
needed=$(objdump -p "$out/fae" | awk '/NEEDED/ {print $2}')
echo "$needed"
if grep -vE '^(lib(c|m|dl|rt|pthread|gcc_s|stdc\+\+)\.so|ld-linux)' <<<"$needed"; then
    echo "It must not need the libraries in the last lines" >&2
    exit 1
fi
ls -l "$out/fae"
