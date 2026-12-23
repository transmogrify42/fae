# Streaming without a GPU

`scripts/benchmark.sh` on 23 December 2026: a virtual machine with 4 CPUs (Intel Xeon at
2.1 GHz), 1920x1080, x264, Ubuntu 24.04. The viewer ran on the same machine, so it used
some of the same CPUs, and there was no network and no window in between.

| | Before | After |
| --- | --- | --- |
| 3D over the whole screen (`glxgears`) | 39 frames/s | 60 frames/s |
| Text scrolling over the whole screen | 54 frames/s | 60 frames/s |
| From a key to the decoded picture, middle of 20 | 45 ms | 10 ms |
| From a key to the decoded picture, slowest of 20 | 48 ms | 18 ms |
| Fae's CPU use, 3D / text / still | 1.5 / 1.9 / 0.01 CPUs | 0.7 / 0.5 / 0.005 CPUs |

What changed:

- Without a GPU, a window that fills the desktop is copied as it is. OpenGL drawing it in
  software and reading it back took 11 to 13 ms for each frame. The copy takes about 1 ms.
- The desktop draws as soon as something changes, instead of at the next tick of a clock.
- A frame that comes a little late no longer delays all later ones.

Each frame now takes about 1 ms to copy, 1 ms to convert its color and 3 to 6 ms to
encode. Encoding is what limits larger sizes.

Not measured: a real network, the time until the client's window is on the screen, video
or photos over the whole screen, which are harder to encode, larger sizes, several
desktops at once, and a GPU.
