# Tests waiting for a GPU machine

The GPU machine starts once, when the code for every test below is written. New tests go
on this list, so that they don't start it by themselves.

1. NVENC encodes a live desktop at 1080p60. First the encoder alone:
   `cargo test -p fae-nvenc -- --ignored --test-threads=1 --nocapture`. Then
   `scripts/benchmark.sh`. The desktop's log says which encoder it uses.
2. `fae start` sets up Chrome by itself: WebGL, WebGPU and video decoding are all on the
   GPU.
3. Chrome has WebGPU and video decoding together in an X11 desktop.
4. Two desktops encode at the same time on one GPU.
