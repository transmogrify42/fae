# fae-xwayland

Two small libraries for what is missing between Xwayland, GNOME and NVIDIA's driver. Programs load them with `LD_PRELOAD`.

## `pixmaps.c`: GNOME on X11

GNOME on X11 draws with the pictures of all windows. NVIDIA's driver can't give it those in Xwayland, neither for GLX
(`GLX_EXT_texture_from_pixmap`) nor for EGL (`EGL_KHR_image_pixmap`). GNOME then copies each window through the main memory, and
crashes when a window changes its size meanwhile, as LibreOffice's does when it opens.

The driver can use the same memory in another way, though. The library makes GNOME use EGL, offers `EGL_KHR_image_pixmap` to it, asks
the X server for the memory of the window's picture (DRI3), and gives that to the driver (`EGL_EXT_image_dma_buf_import`). Nothing is
copied. It only does something in `gnome-shell`. If a part is missing, GNOME copies the windows as before.

It also has GNOME's own pictures shown at once. If Xwayland shows a whole desktop, it knows no screen to follow, and makes up a beat of 60
per second. A picture would wait for the next one, about 18 milliseconds from GNOME's drawing to Fae. Now it is 3.

## `fences.c`: Xwayland

Xwayland hands over a window's new picture before the GPU has drawn it. Most drivers put a fence on the picture's memory, and whoever
shows it waits for that. NVIDIA's driver puts none there, so the picture before is shown now and then, and a video jumps back.

The library puts the GPU's fence there, each time Xwayland hands over a picture (`EGL_ANDROID_native_fence_sync` and
`DMA_BUF_IOCTL_IMPORT_SYNC_FILE`). GNOME waits for it since version 44, and Fae's own compositor for X11 desktops does too. Before Linux
6.0, or if the driver has no such fences, Xwayland waits until the GPU is done instead.

On X11, Fae gives the library to Xwayland itself. On Wayland, GNOME loads it, passes it on to Xwayland and to no other program, and it
takes itself out of the environment. From GNOME 47 on, Xwayland 24.1 also tells GNOME in another way, and then this does no harm.

With an RTX 3060, a video with 60 frames per second went back 16 times in five readings of 5 seconds without it (GNOME 46 on Wayland),
and never with it in 15: GNOME 46 on X11 and on Wayland, and GNOME 48 on Wayland.
