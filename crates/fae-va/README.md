# fae-va

Encodes H.264 with the encoders in AMD's and Intel's GPUs, through VA-API. The desktop is drawn
straight into the encoder's memory, so no picture is copied. VA-API and the driver are loaded when they
are needed, so Fae also starts without them.

The encoder gets a quality for each picture and nothing else. How large a picture may be is decided in
`src/quality.rs`, because each driver keeps such limits in its own way, or not at all.

`src/sys.rs` is made by bindgen 0.66.1 from the headers of libva 1.22 in `crates/fae-vaapi/libva`:

```bash
scripts/bind-va.sh
```

The tests that need a GPU don't run by themselves:

```bash
cargo test -p fae-va -- --ignored --test-threads=1
```
