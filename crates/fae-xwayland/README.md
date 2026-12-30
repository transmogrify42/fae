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

## `wait.c`: Xwayland

Xwayland tells GNOME that a window has a new picture before the GPU has drawn it. Most drivers make GNOME wait for that by
themselves, but NVIDIA's doesn't. GNOME then shows the picture before now and then, and a video jumps back. This library makes Xwayland
wait. It is a workaround. On X11, Fae gives it to Xwayland itself. On Wayland, GNOME loads it, passes it on to Xwayland and to no other
program, and it takes itself out of the environment.

On Wayland, Xwayland 24.1 and GNOME 47 tell each other when a picture is drawn, so it is only for older ones there.

With GNOME 46 and Xwayland 23.2 on an RTX 3060, a video with 60 frames per second had about 1 in 100 pictures that was older than the
one before. With the library it was none in 20 readings of 5 seconds. Xwayland needs about 3% more of a CPU core.
