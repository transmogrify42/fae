# fae-vaapi

Chrome decodes video on the GPU through libva. NVIDIA's driver doesn't support that, and
RHEL 8's libva is too old for the driver that does. So Fae brings three libraries and gives
them to Chrome in its desktops. Nothing is installed.

- `libva/`: [libva](https://github.com/intel/libva) 2.22.0, unchanged, without its parts for
  X11 and Wayland. MIT license.
- `src/va_drm.c`: Fae's own libva-drm, which doesn't need libdrm.
- `nvidia-vaapi-driver/`: [nvidia-vaapi-driver](https://github.com/elFarto/nvidia-vaapi-driver)
  0.0.18. MIT license. Fae reads VP9 headers itself in `src/vp9_header.c`, because the
  original needs GStreamer for that. Look for "for Fae" in `vp9.c` and `vabackend.h` when
  updating it.
- `headers/`: what these need from [EGL](https://github.com/KhronosGroup/EGL-Registry), the
  Linux kernel and [nv-codec-headers](https://github.com/FFmpeg/nv-codec-headers)
  12.1.14.0. Each file has its license at the top.
