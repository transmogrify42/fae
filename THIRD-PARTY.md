# Code from other projects

Fae's own code is under Apache-2.0. The repository also carries code from these projects,
each under its own license:

| Project | Where | License |
| --- | --- | --- |
| x264 | `crates/fae-x264/x264` | GPL-2.0-or-later |
| libva | `crates/fae-vaapi/libva` | MIT |
| nvidia-vaapi-driver | `crates/fae-vaapi/nvidia-vaapi-driver` | MIT |
| EGL, KHR, DRM and FFmpeg's NVIDIA headers | `crates/fae-vaapi/headers` | Apache-2.0 and MIT |
| Photos of a foxglove and seven landscapes from Pexels, changed | `crates/fae-web/pictures` | Pexels License |
| Atkinson Hyperlegible Next and Mono, typefaces | `crates/fae-web/fonts`, `crates/fae-client/fonts` | OFL-1.1 |
| NVIDIA's encoder interface | `crates/fae-nvenc/src/sys` | MIT |
| PP-OCRv6 tiny by PaddlePaddle, networks that read text | `crates/fae-reading/models` | Apache-2.0 |
| potion-base-8M by the Minish Lab, a table of word meanings, changed | `crates/fae-reading/models` | MIT |

The `fae` program contains x264, so the program as a whole is distributed under the GPL,
version 3 or later. Apache-2.0 doesn't fit version 2.

The licenses of Rust packages are checked with `cargo deny check licenses`.
