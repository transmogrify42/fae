# fae-aom

Encodes AV1 with full color on the CPU, for people with a slow connection. The source of
[libaom](https://aomedia.googlesource.com/aom/) comes with the crate `libaom-sys`, which builds it.

Building it needs a C and C++ compiler, CMake and, on x86, nasm.
