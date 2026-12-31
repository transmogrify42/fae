#!/bin/bash
# Prepares a computer for scripts/gpu/one.sh: builds Fae, makes the videos and the text to scroll, all in ~/fae-tests.
# Needs no root. If system packages are missing, it says which ones and stops.
set -e
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p ~/fae-tests/bin
cd ~/fae-tests
export CARGO_HOME=$PWD/cargo RUSTUP_HOME=$PWD/rustup PATH=$PWD/cargo/bin:$PATH
echo "$(. /etc/os-release; echo "$PRETTY_NAME"), Linux $(uname -r), $(nproc) cores, $(free -g | awk '/Mem/{print $2}') GB"
nvidia-smi --query-gpu=name,driver_version,memory.total --format=csv,noheader
echo "session: $XDG_SESSION_TYPE $XDG_CURRENT_DESKTOP, $(gnome-shell --version 2>/dev/null)"
missing=
need() { # PROGRAM PACKAGE
    command -v "$1" >/dev/null || missing="$missing $2"
}
need curl curl; need gcc gcc; need g++ g++; need make make; need cmake cmake; need nasm nasm; need perl perl
need import imagemagick; need wmctrl wmctrl; need ffmpeg ffmpeg; need mpv mpv; need soffice libreoffice-writer
need xdotool xdotool; need Xvfb xvfb; need openbox openbox; need openssl openssl
for package in libxkbcommon-dev libxkbcommon-x11-0 libx11-dev libxext-dev libxtst-dev python3-tk python3-numpy; do
    dpkg -s $package >/dev/null 2>&1 || missing="$missing $package"
done
command -v google-chrome >/dev/null || echo "Google Chrome is missing. Only the view \"web\" needs it."
[ -z "$missing" ] || { echo "Run this first: sudo apt install$missing"; exit 1; }
cp "$here"/{one.sh,use.py,letter.py,quality.py,document.py,probe.c} .
command -v cargo >/dev/null || curl -sSf https://sh.rustup.rs | sh -s -- -y --no-modify-path --profile minimal
(cd "$here/../.." && CARGO_TARGET_DIR=~/fae-tests/target cargo build --release --locked -p fae-cli -p fae-client --bins --examples)
cp target/release/fae target/release/examples/viewer bin/
[ -f video.mp4 ] || { mkdir -p film; curl -sSfLo film/film.mp4 https://distribution.bbb3d.renderfarming.net/video/mp4/bbb_sunflower_1080p_60fps_normal.mp4
F=; for i in $(seq 0 11); do F="$F,drawbox=x=$((i*48)):y=0:w=48:h=48:t=fill:color=black,drawbox=x=$((i*48)):y=0:w=48:h=48:t=fill:color=white:enable='mod(floor((n+$((1<<i)))/$((1<<(i+1)))),2)'"; done
ffmpeg -loglevel error -y -ss 150 -i film/*.mp4 -frames:v 4096 -an -vf "${F:1}" -c:v libx264 -preset veryfast -crf 20 -pix_fmt yuv420p v.mp4; mv v.mp4 video.mp4; 
  F2=; for i in $(seq 0 11); do F2="$F2,drawbox=x=$((i*96)):y=0:w=96:h=96:t=fill:color=black,drawbox=x=$((i*96)):y=0:w=96:h=96:t=fill:color=white:enable='mod(floor((n+$((1<<i)))/$((1<<(i+1)))),2)'"; done
  ffmpeg -loglevel error -y -ss 150 -i film/*.mp4 -frames:v 4096 -an -vf "scale=3840:2160,${F2:1}" -c:v libx264 -preset ultrafast -crf 20 -pix_fmt yuv420p v.mp4; mv v.mp4 video4k.mp4; rm -rf film; }
[ -f report.odt ] && [ -f long.html ] && [ -f table.ods ] || { python3 document.py; [ -f long.html ] || mv page.html long.html; rm -f page.html
  office() { soffice -env:UserInstallation=file://$PWD/office --headless --convert-to $1 --outdir . $2 >/dev/null; }
  [ -f report.odt ] || office odt report.html; office ods table.csv; }
# The same pictures, twice as fast.
[ -f video120.mp4 ] || ffmpeg -loglevel error -y -itsscale 0.5 -i video.mp4 -c copy video120.mp4
gcc -O2 -o probe probe.c -lX11 -lXext -lXtst -lm
echo prepared
