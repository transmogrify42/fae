#!/bin/bash
# Measures Fae desktops on this computer: frame rate, delay, CPU use and the time of each
# step. Run it as an ordinary user after `cargo build --release --workspace --bins --examples`:
#
#   scripts/benchmark.sh [FOLDER WITH fae AND examples/viewer] [WIDTHxHEIGHT]
#
# It needs xterm and glxgears. The viewer runs on the same computer, so it shares the CPU
# and there is no network in between.
set -euo pipefail
built=${1:-target/release}
size=${2:-1920x1080}
number=90
seconds=6

measure() { # NAME VIEWER-COMMANDS PROGRAM...
    local name=$1 commands=$2 folder process before after
    shift 2
    echo "== $name"
    "$built/fae" start $number --size "$size" -- "$@" >/dev/null
    folder=$(echo ~/.local/state/fae/"$(uname -n)"/$number)
    process=$(grep -oE '"pid":[0-9]+' "$folder/desktop.json" | cut -d: -f2)
    sleep 1
    # Fae's own CPU time, without the programs in the desktop and the viewer.
    before=$(awk '{print $14 + $15}' "/proc/$process/stat")
    printf "$commands" | "$built/examples/viewer" "$folder/socket" | grep -vE 'connected|cursor'
    after=$(awk '{print $14 + $15}' "/proc/$process/stat")
    echo "Fae's CPU time: $((after - before))0 ms"
    "$built/fae" stop $number >/dev/null
    grep -E '^(Drawing|Loading|Encoding|The GPU encodes|The CPU encodes|Average|Sending)' "$folder/log"
}

echo "$(grep -m1 'model name' /proc/cpuinfo | cut -d: -f2), $(nproc) CPUs, $size"
gears=(glxgears -geometry "${size}+0+0")
watch="wait 500\nwait ${seconds}000\n"
measure "3D over the whole screen" "$watch" "${gears[@]}"
measure "Text scrolling over the whole screen" "$watch" xterm -fa Monospace \
    -geometry 400x120+0+0 -e bash -c \
    'while :; do printf "%s  line of ordinary text %s\n" "$RANDOM" "$PATH$PATH"; sleep 0.016; done'
measure "Typing" "wait 500\ndelay 30 20\n" xterm -fa Monospace -geometry 200x60+0+0
measure "Nothing moves" "wait 1000\nwait ${seconds}000\n" sleep 1000
