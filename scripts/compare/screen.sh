#!/bin/bash
# screen.sh SIZE RATE | stop: a test screen :98 that draws on the GPU, without a monitor and without root. Xvfb has no GPU, and shows
# neither 4K nor more than 60 frames per second. GNOME makes a monitor that nobody sees, and Xwayland fills it with a screen for X11.
R=~/fae-tests/screen
# Only what this has started.
for p in $(cat $R/pids 2>/dev/null); do { tr '\0' '\n' < /proc/$p/environ; } 2>/dev/null | grep -qx FAE_SCREEN=1 && kill $p 2>/dev/null; done
for i in $(seq 40); do pgrep -u $(id -u) -f "^Xwayland :98 " >/dev/null || break; sleep .25; done
rm -rf "${R:?}"; [ "$1" = stop ] && exit 0
mkdir -p $R/run $R/home; chmod 700 $R/run
# Its own home, so that nobody's settings change.
run() { setsid env -u DISPLAY -u WAYLAND_DISPLAY -u XAUTHORITY -u DBUS_SESSION_BUS_ADDRESS FAE_SCREEN=1 HOME=$R/home XDG_RUNTIME_DIR=$R/run XDG_CONFIG_HOME=$R/home/.config \
    XDG_DATA_HOME=$R/home/.local/share XDG_CACHE_HOME=$R/home/.cache XDG_STATE_HOME=$R/home/.local/state "$@"; }
run dbus-run-session -- gnome-shell --headless --no-x11 --wayland-display=screen --virtual-monitor=$1@$2 >$R/shell.log 2>&1 9>&- &
for i in $(seq 60); do [ -S $R/run/screen ] && break; sleep .25; done; sleep 2
run env WAYLAND_DISPLAY=screen Xwayland :98 -fullscreen -geometry $1 -noreset >$R/x.log 2>&1 9>&- &
for i in $(seq 40); do DISPLAY=:98 xdpyinfo >/dev/null 2>&1 && break; sleep .25; done
# Xwayland says 60, whatever the monitor does, and viewers go by that.
[ $2 = 60 ] || (export DISPLAY=:98; w=${1%x*} h=${1#*x}; clock=$(echo "$w $h $2" | awk '{ printf "%.2f", ($1 + 80) * ($2 + 219) * $3 / 1e6 }')
    xrandr --newmode fast $clock $w $((w + 8)) $((w + 40)) $((w + 80)) $h $((h + 150)) $((h + 158)) $((h + 219))
    xrandr --addmode XWAYLAND0 fast; xrandr --output XWAYLAND0 --mode fast)
for p in $(pgrep -u $(id -u) 'gnome-shell|Xwayland|dbus-run|dbus-daemon'); do { tr '\0' '\n' < /proc/$p/environ; } 2>/dev/null | grep -qx FAE_SCREEN=1 && echo $p; done >$R/pids
DISPLAY=:98 xrandr 2>/dev/null | grep -E ' connected|\*'
