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

Xwayland tells GNOME that a window has a new picture before the GPU has drawn it. Most drivers put a fence on the picture's memory, and
GNOME waits for that since version 44. NVIDIA's driver doesn't put one there, so GNOME shows the picture before now and then, and a video
jumps back.

For GNOME 44 to 46 on Wayland, the library puts the GPU's fence there itself, each time Xwayland hands over a picture
(`EGL_ANDROID_native_fence_sync` and `DMA_BUF_IOCTL_IMPORT_SYNC_FILE`, in Linux 6.0 and newer). GNOME then waits as it does with other
drivers, and Xwayland doesn't. From Xwayland 24.1 and GNOME 47 on, they tell each other, and the library isn't used.

Elsewhere it makes Xwayland itself wait, which is only a workaround: for GNOME older than 44 on Wayland, if the driver or Linux has no
such fences, and on X11, where Fae gives the library to Xwayland.

On Wayland, GNOME loads the library, passes it on to Xwayland and to no other program, and it takes itself out of the environment.

With GNOME 46 and Xwayland 23.2 on an RTX 3060, a video with 60 frames per second went back 16 times in five readings of 5 seconds
without a fence, and never with it.
