# fae-nvenc

Encodes H.264 with the encoder in NVIDIA's GPUs, called NVENC. Pictures get there from
OpenGL through CUDA, without leaving the GPU. Both come with NVIDIA's driver and are loaded
when they are needed, so Fae also starts without them. It needs driver 530 or later.

`src/sys/nvenc.rs` is made by bindgen 0.66.1 from `nvEncodeAPI.h` in
[nv-codec-headers](https://github.com/FFmpeg/nv-codec-headers) 12.1.14.0, as Ubuntu 24.04
ships it. NVIDIA's license for it is in `src/sys/LICENSE`.

The tests that need an NVIDIA GPU don't run by themselves:

```bash
cargo test -p fae-nvenc -- --ignored --test-threads=1
```
