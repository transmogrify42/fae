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

## WebGPU, video decoding and Xfce, second round

Same day, same setup. Chrome played a 1080p60 H.264 video. The decoder is the one Chrome
reported, and the GPU's decoder was busy while it played.

| Chrome in Fae | WebGL | WebGPU | Video decoding |
| --- | --- | --- | --- |
| Wayland app, no flags | GPU | GPU | software |
| Wayland app, video flag | GPU | GPU | GPU |
| Wayland app in a GNOME Wayland desktop, video flag | GPU | GPU | GPU |
| X11 app, video settings | GPU | none | GPU |
| X11 app, Vulkan and WebGPU flags | GPU | GPU | software |

- Video flag: `--enable-features=VaapiOnNvidiaGPUs`.
- X11 video settings: the video flag, `--use-angle=gl-egl` and
  `--render-node-override=/dev/dri/renderD128`. Leaving out the last one lost hardware
  decoding.
- X11 with both: tried two ways. One crashed Chrome's GPU process and the other decoded
  in software.
- Video also needs `nvidia-vaapi-driver` 0.0.18, `LIBVA_DRIVER_NAME=nvidia`, and libva
  1.17 (API version) or newer. Rocky 8 has 1.13, so libva 2.22 was built separately.
- `check-chrome.py` always says "none" for video, even when decoding works. It needs to
  play a video instead.
- The GNOME Wayland desktop was `gnome-shell --nested --wayland`, which ran as an X11
  program inside Fae.
- Xfce's window manager stayed up with `vblank_mode=off` supplied through
  `XDG_CONFIG_DIRS`, with nothing changed in the user's files.

## `fae start`

The same machine, later that day, with no settings made by hand.

- Two Xfce desktops ran at once with Chrome in both. Compositing, rasterization and WebGL
  were on the GPU, at 54 and 55 fps. The window managers stayed up, for a user who had
  Xfce settings saved from before. WebGPU and video decoding still need the Chrome setup.
- GNOME ran from a proper login and drew its desktop, but opened with a box asking for an
  administrator's password "to create a color managed device". Fae still has to solve
  this. Started without a proper login, GNOME stayed black.
- With `nvidia-drm` loaded without `modeset=1`, Fae says that apps draw on the CPU.
- NVIDIA's driver opened 32 encoding sessions, the most that `fae probe` tries.

Encoding five seconds of FFmpeg's moving test picture at 1080p, on 4 CPUs (Xeon 8259CL,
2.5 GHz), in frames per second. This includes reading the file, and is not Fae's own
encoder:

| | 4:2:0 | 4:4:4 |
| --- | --- | --- |
| H.264, NVENC, low latency | 289 | 160 |
| H.265, NVENC, low latency | 279 | 255 |
| H.264, x264, ultrafast | 198 | 124 |
