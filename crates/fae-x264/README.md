# fae-x264

Encodes H.264 on the CPU. `x264/` is the source of
[x264](https://www.videolan.org/developers/x264.html) at version 0.164.3108
(commit 31e19f9), as Ubuntu 24.04 ships it, without its command-line tool. It is licensed
under GPL-2.0-or-later; see `x264/COPYING`.

Two things are changed. In `x264/encoder/ratecontrol.c`, new limits for the size of frames apply at
once. And a picture can say how far its content has moved, so that x264 looks there too. Look for
"for Fae" when updating x264.

Building it needs a C compiler, make and, on x86, nasm 2.13 or later.
