# Streaming from an NVIDIA Tesla T4

Rocky Linux 8, driver 580.196.11, 4 CPUs (Xeon 8259CL, 2.5 GHz), December 23, 2026. From
`scripts/test-gpu.sh`. The viewer decoded on the same 4 CPUs, with nothing between it and
the desktop, so the larger sizes measure the viewer more than Fae.

NVENC encoded everything here. Frames are those that the viewer had decoded.

| | 1920x1080 | 3840x2160 |
| --- | --- | --- |
| 3D over the whole screen | 54 frames/s | 23 frames/s |
| Text scrolling over the whole screen | 60 frames/s | 24 frames/s |
| Key press to decoded picture | 13.8 ms | 57.9 ms |
| Encoding a frame | 5.4 ms | 19.4 ms |
| Fae's CPU time, scrolling text for 6 s | 0.51 s | 1.49 s |
| Fae's CPU time, nothing moving for 6 s | 0.09 s | 0.44 s |

- A still picture in Chrome became exact: every pixel, compared in the client and also in the
  browser client.
- Two desktops with 3D had 50 and 47 frames/s at once, with the encoder 38% busy.
- Twelve desktops at 800x600 all got the GPU's encoder, which was 12% busy. Their 12 viewers
  shared the 4 CPUs and showed 11 to 15 frames/s.
- With the GPU's memory filled up, a running desktop that changed its size moved to the CPU's
  encoder and went on at 57 frames/s. At its next size, with memory free again, it moved back
  to the GPU. Starting a new desktop then failed with a message, because Xwayland itself
  needs memory on the GPU.
- The page in Chrome drew with WebGL on the GPU at about 60 frames/s, for scrolling text and
  for 3D.

## Found and fixed

- Improving a few rows of a still picture encoded the whole picture again, 3.2 MB instead of
  0.7 MB for half of it, because the driver applied the quality to every row.
- Chrome lost the GPU completely in desktops whose window manager lets windows be
  see-through, as Xfce does. It then wants a kind of window that NVIDIA's EGL doesn't have.
  Fae's settings for video decoding need EGL, so it now only uses them where windows are
  solid, and keeps them solid in Xfce. Elsewhere, such as in GNOME, Chrome draws on the GPU
  and decodes video on the CPU.

Not tested: a slow connection to a GPU desktop, other GPUs, and a viewer on another computer.
