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

## Slow and lossy links

Text scrolling over the whole screen, over QUIC through `scripts/slow-link.py`, which
simulates the links from the plan on the same machine. Each ran for 7 seconds, once or
twice, so the numbers vary by some 10 to 20 percent.

| | LAN: 1 ms, 1 Gbit/s | WAN: 80 ms, 1% loss, 20 Mbit/s | Poor: 200 ms, 3% loss, 5 Mbit/s |
| --- | --- | --- | --- |
| At first | 60 frames/s | 13 frames/s | 1 frame/s |
| With BBR | 60 frames/s | 39 frames/s | 20 frames/s |
| Quality follows the link too | 60 frames/s | 60 frames/s | 48 frames/s |
| A picture arrives and is confirmed after | 7 ms | 125 to 147 ms | 404 to 421 ms |
| The slowest 5% take longer than | 9 ms | 194 to 197 ms | 635 to 1031 ms |
| From a key to the decoded picture, while nothing else moves | 15 ms | 95 ms | 215 ms |

On the poor link lost packets hold up everything behind them, because all pictures use one
ordered stream. The plan has the ways around that for later.

Not measured: a real network, the time until the client's window is on the screen, video
or photos over the whole screen, which are harder to encode, larger sizes, several
desktops at once, and a GPU.
