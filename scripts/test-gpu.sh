#!/bin/bash
# Runs every test from docs/GPU-TESTS.md on this computer. Run it as an ordinary user after
# `cargo build --release --workspace --bins --examples`:
#
#   scripts/test-gpu.sh [FOLDER WITH fae AND examples/viewer] [FOLDER FOR RESULTS]
#
# It needs an NVIDIA, AMD or Intel GPU, Xfce, Chrome, xterm, glxgears and Python 3. It takes about four
# minutes and keeps going after a failure, so that one run answers everything.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
built=$(realpath "${1:-target/release}")
results=${2:-gpu-results}
mkdir -p "$results"
results=$(realpath "$results")

stop() { "$built/fae" stop "$1" >/dev/null 2>&1; }
folder_of() { echo ~/.local/state/fae/"$(uname -n)/$1"; }
view() { # NUMBER COMMANDS
    printf "$2" | timeout 60 "$built/examples/viewer" "$(folder_of "$1")/socket" 2>&1
}
start_xfce() { # NUMBER PROGRAM: runs it in an Xfce desktop
    "$built/fae" start "$1" --size 1920x1080 -- bash -c "startxfce4 & sleep 8; $2; sleep 1000"
}
finished() { # FILE: waits for the last line of a check
    timeout 80 bash -c 'until grep -q "^DONE" "$0" 2>/dev/null; do sleep 1; done' "$1"
    cat "$1"
}

echo "== The computer"
"$built/fae" probe
if command -v nvidia-smi >/dev/null; then
    encoder=fae-nvenc
    nvidia-smi --query-gpu=name,driver_version,utilization.encoder --format=csv
else
    encoder=fae-va
fi

echo "== The encoder alone"
if [ -x "$built/$encoder-tests" ]; then
    # Built on another computer, for a machine without Rust.
    "$built/$encoder-tests" --ignored --test-threads=1 --nocapture
elif command -v cargo >/dev/null; then
    (cd "$here/.." && cargo test --release -p "$encoder" -- --ignored --test-threads=1 --nocapture)
else
    echo "Not tested: cargo is not installed"
fi

echo "== Decoding in the client"
if command -v cargo >/dev/null; then
    (cd "$here/.." && cargo test --release -p fae-client the_gpu_decodes -- --nocapture)
else
    echo "Not tested: cargo is not installed"
fi

echo "== One desktop at 1080p"
"$here/benchmark.sh" "$built" 1920x1080
echo "== One desktop at 3840x2160"
"$here/benchmark.sh" "$built" 3840x2160

echo "== A still picture gets exact"
mkdir -p "$results/color"
"$here/check-color.py" make "$results/color" 1920 1080
start_xfce 91 "google-chrome --no-first-run --kiosk --test-type --password-store=basic \
    '--user-data-dir=$results/color/chrome' 'file://$results/color/picture.html'" >/dev/null
sleep 16
view 91 "wait 10000\nsave $results/color/saved.png\n" | grep frames
"$here/check-color.py" compare "$results/color/saved.png"
grep encodes "$(folder_of 91)/log"
stop 91

echo "== Chrome as Fae starts it, in two desktops at once"
for number in 91 92; do
    out=$results/chrome-$number.txt
    rm -f "$out"
    start_xfce $number "'$here/check-chrome.py' --hold 5 > '$out' 2>&1; echo DONE >> '$out'"
done
for number in 91 92; do
    finished "$results/chrome-$number.txt" | grep -E '^(Browser|PASS|FAIL|Gave)'
    view $number "wait 500\nsave $results/desktop-$number.png\n"
    grep encodes "$(folder_of $number)/log"
    stop $number
done

echo "== Two desktops encoding at once"
for number in 91 92; do
    "$built/fae" start $number --size 1920x1080 -- glxgears -geometry 1920x1080+0+0 >/dev/null
done
sleep 1
for number in 91 92; do view $number "wait 500\nwait 6000\n" >"$results/both-$number.txt" & done
sleep 3
[ $encoder = fae-nvenc ] && nvidia-smi --query-gpu=utilization.gpu,utilization.encoder,encoder.stats.sessionCount --format=csv
wait
for number in 91 92; do
    grep frames "$results/both-$number.txt" | tail -1
    grep encodes "$(folder_of $number)/log"
    stop $number
done

# A window that someone drags larger does this. NVIDIA's driver once crashed the desktop within 20 of them.
echo "== 120 new sizes"
start_xfce 94 true >/dev/null
sleep 4
sizes="wait 1000\n"
for number in $(seq 120); do
    sizes+="resize $((700 + number * 7919 % 1850 / 2 * 2)) $((500 + number * 6101 % 900 / 2 * 2))\n"
    sizes+="wait $((60 + number % 4 * 110))\n"
done
view 94 "$sizes" | grep ended
if "$built/fae" list | grep -q :94; then
    echo "PASS the desktop still runs"
else
    echo "FAIL the desktop is gone"
fi
stop 94

# Chrome allows WebGPU next to OpenGL only in Wayland, so X11 needs another way.
echo "== WebGPU and video together in X11"
attempt() { # NAME FLAGS
    local out=$results/x11-$1.txt chrome=$results/x11-$1
    # Later flags win over the ones that Fae's script sets.
    printf '#!/bin/sh\nexec google-chrome %s "$@"\n' "$2" >"$chrome"
    chmod +x "$chrome"
    rm -f "$out"
    start_xfce 93 "'$here/check-chrome.py' --chrome '$chrome' > '$out' 2>&1; echo DONE >> '$out'" \
        >/dev/null
    echo "-- $1: $2"
    finished "$out" | grep -E '^(PASS|FAIL|Gave)'
    stop 93
}
webgpu="--enable-unsafe-webgpu"
video="VaapiOnNvidiaGPUs,VaapiIgnoreDriverChecks"
vulkan="Vulkan,VulkanFromANGLE,DefaultANGLEVulkan"
attempt opengl "$webgpu --use-webgpu-adapter=opengles"
attempt vulkan "$webgpu --enable-features=$video,$vulkan --use-angle=vulkan"
attempt mixed "$webgpu --enable-features=$video,Vulkan,ForceEnableWebGpuInterop"
echo "== Done. More is in $results"
