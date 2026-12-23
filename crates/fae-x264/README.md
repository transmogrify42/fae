# fae-x264

Encodes H.264 on the CPU. `x264/` is the source of
[x264](https://www.videolan.org/developers/x264.html) at version 0.164.3108
(commit 31e19f9), as Ubuntu 24.04 ships it, without its command-line tool. It is unchanged
and licensed under GPL-2.0-or-later; see `x264/COPYING`.

Building it needs a C compiler, make and, on x86, nasm 2.13 or later.
