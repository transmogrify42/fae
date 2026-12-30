# fae-xwayland

Xwayland tells GNOME that a window has a new picture before the GPU has drawn it. Most drivers make GNOME wait for that by
themselves, but NVIDIA's doesn't. GNOME then shows the picture before now and then, and a video jumps back.

Xwayland 24.1 and GNOME 47 tell each other when a picture is drawn. For older ones, this small library makes Xwayland wait. It is a
workaround: GNOME loads it, passes it on to Xwayland and to no other program, and it takes itself out of the environment.

With GNOME 46 and Xwayland 23.2 on an RTX 3060, a video with 60 frames per second had about 1 in 100 pictures that was older than the
one before. With the library it was none in 20 readings of 5 seconds. Xwayland needs about 3% more of a CPU core.
