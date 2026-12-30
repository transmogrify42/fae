#!/bin/bash
# wheel.sh [TIMES]: turns the wheel 240 steps down and 240 up, one each 16 ms, for good or so many times.
for ((i = 0; i < ${1:-1000000}; i++)); do xdotool click --repeat 240 --delay 16 5; xdotool click --repeat 240 --delay 16 4; done
