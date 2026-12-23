# Desktop prototype on an NVIDIA Tesla T4

Rocky Linux 8, driver 580.196.11, Chrome 159, December 23, 2026. Chrome ran with its
sandbox on and no graphics flags.

| | Fae, Xfce | Fae, GNOME 3.32 | Headless Xorg, GNOME |
| --- | --- | --- | --- |
| Compositing and rasterization | GPU | GPU | GPU |
| WebGL | GPU, 55 fps | GPU, 56 fps | GPU, 154 fps |
| WebGPU | none | none | none |
| Video decoding | software | software | software |

- Rocky's own Xwayland 21.1.3 works. So does 23.2.6, tried with Xfce.
- Two desktops ran on the GPU at once, both with Chrome using it.
- WebGPU worked in Fae after starting Chrome with flags that allow it. Video decoding
  did not. Headless Xorg lacks both too. These are
  open problems for Fae to solve.
- Fae draws at 60 fps. Xorg had no such limit, so the frame rates don't compare speed.

What it needed:
- `nvidia-drm` loaded with `modeset=1`.
- Fae has to provide the `wl_drm` protocol, because NVIDIA's driver doesn't.
- Xfce's window manager (4.16) crashes at startup on NVIDIA. It uses
  `GLX_EXT_texture_from_pixmap` without checking for it, and the driver doesn't offer it
  under Xwayland. It works with `xfwm4 --vblank=off`, and on headless Xorg.
- GNOME showed only a black screen until it was started in a proper login session.

Not tested: AMD, Intel, other NVIDIA GPUs, long runs, keyboard and mouse.
