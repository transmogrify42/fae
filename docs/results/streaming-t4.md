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

## Again on December 25, 2026

The same computer and script, after the changes for recordings, watermarks, lost packets and AMD and Intel GPUs. The first run
also had the test viewer on the same 4 CPUs.

| | 1920x1080 | before | 3840x2160 | before |
| --- | --- | --- | --- | --- |
| 3D over the whole screen | 59 frames/s | 54 | 16 frames/s | 23 |
| Text scrolling over the whole screen | 60 frames/s | 60 | 17 frames/s | 24 |
| Key press to decoded picture | 13.5 ms | 13.8 ms | 47.4 ms | 57.9 ms |
| Encoding a frame | 5.4 ms | 5.4 ms | 20.2 ms | 19.4 ms |

- 4K has fewer frames, but they arrive sooner: 50 instead of 98 ms from sending to confirming, for 3D. The likely reason is that
  Fae now sends no more than the viewer can decode, and that its pictures are three to five times as large. The viewer decodes on the CPU.
  What Fae itself can do in 4K still needs a viewer on another computer.
- A still picture is exact again, and Chrome uses the GPU for WebGL and H.264 as before.
- Two desktops with 3D had 49 and 40 frames/s at once, before 50 and 47.
- Two monitors, 3840x1080 together: 30 frames/s with NVENC. Three monitors, 5760x1080: 20 frames/s, encoded by the CPU, because
  NVENC takes no H.264 wider than 4096.
- 1366x768, 1500x900 and 1922x1082, changed while it ran: 53 to 59 frames/s with NVENC.
- Watermarks with NVENC cost nothing that could be measured: 59 frames/s and 13.8 ms with the visible one, 57 and 13.7 ms with the
  hidden one, 59 and 13.7 ms with none. The visible one was looked at in a saved picture. The hidden one wasn't looked for.

## NVENC, Vulkan and H.265 on the same recordings

240 pictures of 1920x1080, encoded with FFmpeg 8.1 and a fixed quality for the least delay. PSNR of the brightness.

| Recording | Encoder | H.264 | H.265 |
| --- | --- | --- | --- |
| Scrolling text | NVENC, as Fae uses it (P4) | 1.88 Mbit/s, 47.6 dB | 1.98 Mbit/s, 50.2 dB |
| Scrolling text | Vulkan | 3.80 Mbit/s, 46.0 dB | 2.52 Mbit/s, 49.3 dB |
| Gears | NVENC, as Fae uses it (P4) | 4.54 Mbit/s, 55.2 dB | 3.79 Mbit/s, 57.0 dB |
| Gears | Vulkan | 4.50 Mbit/s, 53.3 dB | 3.93 Mbit/s, 56.0 dB |

- NVIDIA keeps NVENC. Vulkan's H.264 needs twice the data for scrolling text.
- With NVENC, H.265 is 1.8 to 2.6 dB better at about the same data or less.
- Fae's own encoder for Vulkan passes its tests on the T4, without a complaint from the checks of Khronos. Whether its pictures
  are right wasn't checked. A desktop can't use it on NVIDIA, because OpenGL there can't draw into one of the formats it needs.

## Decoding on the GPU

`gpu-video` 0.5, which decodes H.264 with Vulkan, against `rusty_h264` on one core of the same computer. The gears, 120 pictures.
The two pictures that were compared had no wrong pixel.

| | On the GPU | Its CPU time | On the CPU |
| --- | --- | --- | --- |
| 1920x1080 | 1.8 to 2.1 ms | 0.2 ms | 3.5 to 4.1 ms |
| 3840x2160 | 5.5 to 5.8 ms | 0.25 ms | 13.5 to 14.7 ms |

## New sizes

A Mac was the first other computer to connect to a desktop here, and the desktop crashed as soon as its window gave it a new size. It was
in one of the driver's own threads (580.196.11), and so was every crash after it. Random sizes, 60 to 900 ms apart, crashed Fae
within 20 of them. Asking the encoder to finish first didn't help, and neither did letting only one thread call the driver at a time.

Since the old encoder ends before the next one starts, two desktops got more than 300 new encoders at the same time as each other,
without a crash. Before that, about 800 encoders that followed each other in a small test had none either.
