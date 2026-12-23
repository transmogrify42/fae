# Tests waiting for a GPU machine

The GPU machine starts once, when the code for every test below is written. New tests go
on this list, so that they don't start it by themselves. The code for all of these is
ready, and `scripts/test-gpu.sh` runs them in one go.

1. NVENC encodes a live desktop at 1080p60. The desktop's log says which encoder it uses.
2. `fae start` sets up Chrome by itself: WebGL and video decoding are on the GPU.
3. Chrome has WebGPU and video decoding together in an X11 desktop. Chrome's own code rules
   out the obvious way: next to OpenGL it only allows WebGPU in Wayland. The script tries
   three others.
4. Two desktops encode at the same time on one GPU.
5. A still picture in Chrome becomes exact while NVENC encodes. The GPU finds the blocks that
   changed, and Fae copies the original pixels from it for full color and for the strips.
