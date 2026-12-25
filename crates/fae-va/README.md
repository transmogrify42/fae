# fae-va

Encodes H.264 with the encoders in AMD's and Intel's GPUs. `src/lib.rs` is all that others use. Behind it are two ways:

- `src/vulkan` uses Vulkan Video, and comes first. It needs a driver with `VK_KHR_video_encode_quantization_map`, which AMD's
  has since Mesa 26.
- `src/va` uses VA-API, for all others.

OpenGL draws the desktop into memory that the encoder can use. The libraries are loaded when they are needed, so Fae also starts
without them.

The encoder gets a quality for each picture and nothing else. How large a picture may be is decided in
`src/quality.rs`, because each driver keeps such limits in its own way, or not at all.

`src/va/sys.rs` is made by bindgen 0.66.1 from the headers of libva 1.22 in `crates/fae-vaapi/libva`:

```bash
scripts/bind-va.sh
```

The tests that need a GPU don't run by themselves. They try both ways, on `/dev/dri/renderD128` or the one in `FAE_GPU`:

```bash
cargo test -p fae-va -- --ignored --test-threads=1
```
