#!/bin/bash
# wheel.sh PRODUCT [TIMES]: turns the wheel 240 steps down and 240 up, one each 16 ms, for good or so many times.
# X11 has a button for each way. winit 0.30, which Fae's app is made with, takes both the press and the release of a real one for a step
# (fixed in 0.31). A mouse doesn't have that problem, because its buttons are only imitated. So the app gets one of the two for each step.
steps() { # PRODUCT BUTTON
    if [ $1 = app ]; then
        local all=(); for _ in $(seq 120); do all+=(mousedown $2 sleep 0.016 mouseup $2 sleep 0.016); done
        exec xdotool "${all[@]}"
    fi
    exec xdotool click --repeat 240 --delay 16 $2
}
for ((i = 0; i < ${2:-1000000}; i++)); do (steps $1 5); (steps $1 4); done
