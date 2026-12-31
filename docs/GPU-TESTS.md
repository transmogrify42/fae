# Tests waiting for a GPU machine

The GPU machine starts once, when the code for every test below is written. New tests go
on this list, so that they don't start it by themselves. The code for all of these is
ready, and `scripts/test-gpu.sh` runs them in one go.

All of the first list ran on December 23, 2026 ([results](results/streaming-t4.md)). `scripts/test-gpu.sh`, several monitors,
watermarks, Vulkan Video and H.265 ran on December 25. Next:

1. The pictures of Vulkan Video in `fae-va`: decoded, and compared with what went in.
2. A slow and lossy connection to a GPU desktop, and a second person on a fast one.
3. 4K with the viewer on another computer, to see what Fae itself can do.
4. One-pixel color lines and small colored text with NVENC while something moves.
5. Everything in `scripts/test-gpu.sh` again after larger changes to drawing or encoding.
6. Four people in one desktop, one on the poor link, with the viewers on another computer: the
   others keep their frame rate.
7. `scripts/test-map.html` in Chrome: a map in 3D from MapLibre that never stops moving, with a video on it.
8. A film in 1080p60 and 4K, with Chrome decoding on the GPU, and how far its sound is from the picture.
9. GravityMark and Unigine Heaven or Superposition in Fae and on a plain X server with the same GPU:
   the score, and the frame rate that arrives.
10. Blender's Open Data benchmark in Fae and without it. It mostly measures rendering, so this shows
   whether programs lose speed in Fae.
11. `fae start :0` with an X server on the GPU and NVENC: the picture, the frame rate and the CPU's load.
12. `fae start :0` with KDE on Wayland: the picture, several monitors and the question at the monitor.
    KDE 5.27 gives no picture without a graphics card.
13. `fae start :0` with GNOME on Wayland and NVENC: the frame rate and the CPU's load.
14. The console's GPU and encoder load, for servers and for each person, while two people use the GPU.
15. A desktop in a container with `fae start --image`: whether OpenGL and Vulkan use the GPU, without a
    privileged container, and how fast it is next to one without a container.
16. Decoding on the GPU in the native client: `scripts/test-gpu.sh` compares its pictures with the CPU's. Then a desktop at 4K,
    and the delay and the CPU's load with and without it.
17. A client on a screen with 120 or 144 Hz: what `xrandr` in the desktop says, how many frames per second arrive at 1080p and 4K,
    and the load of the GPU next to 60.
18. `fae start` with GNOME 50 on Ubuntu 26.04: two monitors, a new size and a watermark. 4K with the viewer on another computer. The
    first part, at 1080p, passed on December 28 (see `PLAN.md`).
    With `--gpu` for GNOME's GPU and for a file that isn't one, and the udev rule from the docs. The same for numbers 12 and 13.
19. `fae start` with KDE on Wayland: whether its picture stays on the GPU until it is encoded, and the frame rate at 1080p and 4K.
20. Suspending an unused desktop (`suspend-after-minutes = 1` in `~/.config/fae/idle.toml`) for ten minutes and longer, with Chrome
    playing a video and WebGL, a program with Vulkan, one with CUDA and a real CAD program. After waking, all go on without an error
    from the driver. Also how much of the GPU's memory they keep, whether the GPU rests, and whether another desktop on the same GPU
    goes on while the first one sleeps, also when it was frozen in the middle of drawing.

21. The memory of Fae and of the GPU when pictures come through the main memory, which was 10 GB on December 28.
22. Scrolling in LibreOffice in a desktop on X11 with a GPU, with and without `GDK_RENDERING=similar`.
    It had 8.6 frames per second before Fae let GTK 3 draw its windows itself.
23. Done: GNOME 46 on X11 crashed in Fae when LibreOffice opened on an NVIDIA GPU (RTX 3060, driver 620.85.02, Ubuntu 24.04 in a container).
    The driver doesn't give GNOME the pictures of windows in Xwayland. GNOME then copied each window with `XShmGetImage`, and quit with an X
    error when a window had changed its size meanwhile. `crates/fae-xwayland` gives GNOME those pictures in another way now, without a
    copy, and its README says how. For a while, Fae started GNOME on Wayland instead. Now an account gets the one it is set to again.

    A key took 31 ms there, and 10 on Wayland. Xwayland kept each of GNOME's pictures until the next beat of a screen that isn't there.
    GNOME's pictures are shown at once now. One session with Fae's app in 1080p on December 30, viewer and server on the same computer:

    | p90 of the readings, the worse end | Typing | Scrolling | Video drawn by the GPU | Video through the main memory |
    |---|---|---|---|---|
    | Delay of a key | 10.6 ms | | | |
    | Frames per second | | 60.0 | 60.0 | 60.2 |
    | Steps back | | | 0 | 0 |
    | Data | 0.1 Mbit/s | 7.6 Mbit/s | 31.3 Mbit/s | 31.1 Mbit/s |
    | Server's CPU | 2% | 31% | 14% | 42% |
    | Viewer's CPU | 2% | 30% | 44% | 53% |

    GNOME 40 (Rocky Linux 9), 42 (Ubuntu 22.04), 43 (Debian 12), 44, 45 and 47 (Fedora) and 48 (Debian 13) also ran on X11 on this GPU in containers: 200 fast changes of
    LibreOffice's size, the overview and four more starts of LibreOffice, and GNOME lived on each time. Speed was only measured with 46.
    GNOME 40 doesn't start for an account that lingers but isn't signed in. That has nothing to do with the GPU.

    Looked at: letters, scrolled text and both videos in the app with GNOME 46, and LibreOffice before and after scrolling with the others.
    KDE Plasma 5.27 on X11 (Ubuntu 24.04 in a container): its window manager crashed at the start and after that again, because
    Xwayland has no GLX_EXT_texture_from_pixmap with NVIDIA's driver. As a workaround, Fae now has it draw without see-through windows and
    shadows, as in Xfce, and it doesn't crash any more. Its speed hasn't been measured since. Another desktop on the same GPU broke in that time: a build that
    was a day older, in which GNOME couldn't open the GPU at its start. Containers with systemd announce all devices of the computer
    again, GNOME then tried to add the GPU, and couldn't draw any more. That is what the log says; it couldn't be repeated in a
    container. A newer build opens the GPU at its start, and went on after the same announcement. `scripts/compare/run.sh` turns the
    announcement off. Not tested: Cinnamon on X11.

    On Wayland:
    - GNOME leaves out a picture that comes a bit sooner than the stream's rate allows, so Fae asks for twice the rate, and all 60 come.
    - About 1 in 100 was older than the one before, because Xwayland 23.2 gives a picture to GNOME before the GPU has drawn it.
      NVIDIA's driver puts no fence on the picture that GNOME could wait for. `crates/fae-xwayland` does that now, for every version and on
      X11 too. In five readings each, a video went back 0 times on X11 and on Wayland with GNOME 46, and on Wayland with 48. Without the
      fences, it went back 16 times on Wayland with 46, but only
      once on X11, so five readings there prove less. All had 60 frames per second, and a key took 10.6, 10.8 and 11.9 ms (p90).
    - The same with GNOME 47: 60 frames per second, no step back in five readings.
    - GNOME 42 to 45, each in a container: 60 frames per second and no step back in five readings each. A key took 23.2, 22.9, 22.7 and
      14.7 ms (p90), with 47 20.4 ms, and with 46 and 48 11.3 and 11.7 ms in the same session. Why it is slower with 42 to 44 and 47 is not
      known. Four faults were in the way: Fae didn't take pictures in the main memory after the GPU's had been agreed on (43), started
      WirePlumber in a way that Ubuntu 22.04's doesn't know (42), didn't have GNOME tell Xwayland how NVIDIA lays out pictures (42 and 43),
      and scrolled before the mouse had moved, which crashes GNOME itself (45, and 44 also ended).
    - The containers of 42 to 44 needed a newer `libnvidia-egl-wayland` than their systems have: NVIDIA's own 1.1.24. Without one that fits
      the driver, programs draw on the CPU or not at all.
    - GNOME 40 (Rocky Linux 9) and 41 (Fedora 35) can't add monitors to a session that has started, and crash in their own code when a
      stream goes on after a pause, gets another size, or is used again without anything new. So Fae makes their streams before the start,
      never pauses them, and takes another one for another size.
      Both came through 40 changes of size, 8 connections, and two monitors that were moved, resized and removed. 40 showed 60 frames per
      second with no step back in five readings, but before the last of these changes. The speed of the final code wasn't measured with
      either, and that of 41 never.
    - GNOME 3.32 (Rocky Linux 8) on X11, in a container: it didn't start, because it looks for `libGLESv2.so`, which only packages for
      developers have. Fae gives it `libGLESv2.so.2` now. 60 frames per second and no step back in five readings, scrolling at 58 to 60, and
      a key takes 11.0 ms (p90). It went through 200 changes of a window's size and four restarts of LibreOffice. Not tested: Rocky Linux 8's
      own kernel, because a container has that of the computer.
    - Without the driver's fences, as with an older one, Xwayland waits for the GPU: 60 frames per second and no step back in five readings
      each on X11 and on Wayland with GNOME 46. Older versions of Linux take the same way, but weren't tried.
    - Without the GPU's entries in `/run/udev`, `tags` included, as in a container, GNOME finds no GPU. The pictures then come through the
      main memory: 48% CPU instead of 35%, and 14 ms for a key.

    Programs that only know PipeWire had no speakers on Ubuntu 24.04. PipeWire 1.0's module for sound servers crashed at about one start in
    six, and WirePlumber 0.4 didn't choose the speakers. PipeWire writes into a pipe now, and Fae reads it. X11 desktops have a PipeWire of
    their own now too. A tone of two seconds arrived whole and without a gap in 12 of 12 new desktops, six on X11 and six
    on Wayland. Not tested: PipeWire's programs on X11 in other systems, and what listening to it is like.
24. Done: why NVENC used all 50 Mbit/s for a 1080p video. With a limit for the data, it ignores the quality that it was asked for, and makes
    the picture finer until the limit is reached. A floor for the quantizer stops that. It was 19 at first, and is 10 now, with colors
    3 finer: 28 Mbit/s instead of 10, for 3 dB of brightness and 4 dB of all colors.
25. How much data NVENC needs while text is scrolled, and whether it finds where the text came from. x264 didn't until December 28.

## On one computer with an NVIDIA GPU

`scripts/gpu/prepare.sh` builds Fae and what the tests need in `~/fae-tests`, without root. Then `scripts/gpu/one.sh` starts a
virtual desktop and its viewer on the same computer and measures the frame rate, the key delay, the CPU, the memory and the GPU:

    scripts/gpu/one.sh gnome 1920x1080 "app web decode" "video scroll letter"
    scripts/gpu/one.sh gnome 3840x2160 "app decode" "video4k scroll"
    scripts/gpu/one.sh kde 1920x1080 "app" "video scroll letter"

The results are in `~/fae-tests/results.txt`, with a picture of each test beside it. Look at the pictures before trusting a
number. It takes over nothing on the real screen, and only stops programs that it started. The viewer shows its picture on a test
screen without a GPU, so its own load is higher than on a real one. This was tried with GNOME and KDE without a GPU, and
with GNOME 50 on an RTX 3060. KDE on a GPU hasn't run yet.

The test screen can't show the GPU's memory (it has no DRI3), so the driver copied each picture back. The app now draws on the CPU on
such X11 screens. GNOME, RTX 3060 and 24 cores, one run each. The load is the app's, in percent of a core:

| App on a test screen | Before | Now |
| --- | --- | --- |
| Video, 1920x1080 | 19.2 fps, 103% | 59.8 fps, 64% |
| Scrolling, 1920x1080 | 33.5 fps, 103% | 59.8 fps, 62% |
| Typing, median delay | 61.2 ms, 24% | 11.9 ms, 2% |
| Video, 3840x2160 | 4.9 fps, 104% | 29.2 fps, 92% |
| Scrolling, 3840x2160 | not measured | 49.8 fps, 131% |
| Typing, 3840x2160, median delay | not measured | 26.8 ms, 6% |

The view `decode` got 59.9 pictures per second of the 1080p video. Fae's server took 12% of a core for it.

The view `web`, in Chrome 159 on the same test screen, one run each. The load is all of Chrome's:

| Chrome on a test screen | 1920x1080 | 3840x2160 |
| --- | --- | --- |
| Video in 1080p60 | 60.0 fps, 110% | 22.8 fps, 130% |
| Scrolling | 58.5 fps, 123% | 13.1 fps, 131% |
| Typing, median delay | 18.3 ms, 14% | 44.2 ms, 22% |

Why it is slow at 4K isn't known. The test screen may be the reason, as it was for the app. Chrome on a real screen wasn't measured.

- `decode` says nothing about `scroll` and `letter`, because only the app's window passes on the wheel and the keys.
- A new GNOME desktop lost the first key, and the first click and movement of the mouse. Fixed. The first key takes 31 ms at 1080p and
  97 ms at 4K.
  The first swipe with a finger was lost too. Fixed: the first one now arrives 100 ms later, and the next ones at once.
- Pictures of the test screen while it scrolls can show parts of two frames: 2 of 4 before and none of 4 now at 1080p, but 2 of 4 now
  at 4K. They are whole when it stops at 1080p.
- `one.sh` doesn't measure the app on a real screen. That was done by hand, in a window of 2592x1377 pixels on GNOME on Wayland at
  60 Hz. The app draws with the GPU there. One run each, counted from what the app gave to GNOME. Someone else in the same desktop
  scrolled and typed, so the keyboard, GNOME's own drawing and the monitor aren't in the delay:

  | App on a real screen | Desktop of 1920x1080 | Desktop of 3840x2160 |
  | --- | --- | --- |
  | Video in 1080p60 | 60.0 fps, 11% | 60.1 fps, 12% |
  | Scrolling | 59.9 fps, 10% | 59.9 fps, 11% |
  | Typing, median delay | 9.9 ms, 4% | 10.1 ms, 4% |

  The video and the scrolling looked good to the person at the screen. Not tested there: full screen.
- Clipboard, with GNOME 50 on Wayland on both sides: someone copied text in both directions with the app. Pictures were tested with the
  scripted viewer instead: one of 640x400 arrived in the desktop with every pixel right, and one came out with all its bytes. Not
  tested: pictures with the app itself, and formatted text.
- Sound, with the app on the same real screen and a film in mpv: as loud as without Fae, no gaps in 10 seconds, and clean to the
  person who listened. With a flash and a beep every two seconds, the sound comes 85 ms after the picture at first, less than 40
  after 20 seconds, and then stays at about 25. Three runs. That compares the picture that the app gives to GNOME with the sound
  that it gives to PipeWire, so the monitor and the speakers aren't in it. Why it starts later isn't known.

## Fae next to Selkies, KasmVNC and TigerVNC

`scripts/compare/run.sh` gives each product the same GNOME and the same programs in a container with Ubuntu 24.04, and shows it in
its own viewer on the same computer, over a test screen that nobody sees. It needs from the administrator: Docker for this account
(which is as much as root), and the NVIDIA Container Toolkit for a GPU. Besides that:

1. Run `scripts/gpu/prepare.sh`. Install `tigervnc-viewer` and Google Chrome for the viewers.
2. Put these in `~/fae-tests/bin`: the program `selkies` 2.3.1, and the packages for Ubuntu 24.04 of KasmVNC 1.5.0 and of VirtualGL.
   Selkies and KasmVNC need VirtualGL to use a GPU. TigerVNC comes from Ubuntu.
3. Run it for everything, or for one part at a time:

       scripts/compare/run.sh gpu "app fae selkies kasm tiger" "video gpuvideo scroll letter" "good bad bandwidth delay"

| Test | What is measured |
|---|---|
| `video` | A film at 60 frames per second: frames, stutters, freezes, and how close the picture is to the film |
| `scroll` | A long LibreOffice document that never stops: frames and freezes |
| `web` | A long page in Chrome that never stops: the same. The rounds use this one, because GNOME on X11 with NVIDIA usually crashes in the others when LibreOffice opens |
| `letter` | From pressing a key until the screen changes: mean, spread, median, p10, p90, p99, the first key and lost keys |

Every line also has the data, the CPU and memory of server and viewer, and the GPU.

| Link | What it is |
|---|---|
| `good` | No limits. Video five times, scrolling three times, 60 keys |
| `bad` | 20 Mbit/s and 40 ms, and every 30 seconds: 4 s with 5% loss and uneven delays, 4 s with 1 Mbit/s, and 1 s with nothing at all. Each test lasts a minute. It also says how many seconds each product takes to recover |
| `bandwidth` | 250 and 500 kbit/s, 1, 2, 5, 10, 20, 50 and 100 Mbit/s, with a round trip of 40 ms and no loss |
| `delay` | Round trips of 5, 10, 20, 40, 80, 150, 250 and 400 ms, with 20 Mbit/s and no loss |

One run says little, because everything it repeats happens in one session. `rounds.sh` starts every product anew for each round, in
random order, and `stats.py` shows the mean, its 95% interval and the ratio to Selkies in the same rounds:

    scripts/compare/rounds.sh 8 gpu "app fae selkies-plain kasm-plain tiger-plain" "video web letter"
    scripts/compare/stats.py ~/fae-tests/compare.txt selkies-plain

- A round is one sample. If rounds differ by 10%, as they did without a GPU, a real difference of 20% is found in 87 of 100 cases with
  six rounds, and in 97 with eight. If they differ by 5%, that holds for a difference of about 10%. So run eight.
- Selkies, KasmVNC and TigerVNC go without VirtualGL (`selkies-plain`, `kasm-plain`, `tiger-plain`). Selkies uses the GPU by itself. With
  VirtualGL, GNOME crashed in the other two when LibreOffice opened, and their keys were slower. The desktop of Selkies turns black in some
  sessions, with and without it. They are repeated, and counted in `compare.txt` as "broken session".
- Don't stop early because the numbers look good, and don't add rounds until they do.
- Three rounds do for the steps of `bandwidth` and `delay`. They show the shape of a curve, but no difference at a single step.
- Which values count was decided before measuring: the ones in `stats.py`. Of 20 comparisons, about one looks real by chance, so only
  trust one that fits with the others.

To keep it fair:

- On the good link, all have about the same picture quality. Selkies is set to `--video-crf=20` for the video and 14 for scrolling. On a
  GPU, check this with the measured quality first, and change `SELKIES` if it differs by more than 1 dB.
- On all other links, each product adapts as it does on its own. Compare the quality there too: more frames of a worse picture are
  not better.
- Limits, loss and delay are only on the way from the server to the viewer, where the data is. They apply to TCP and UDP alike.
- Run nothing else at the same time, look at every picture, and run each product again in another order before trusting a
  difference below 10%.
- The goal is 20% better than Selkies in everything. In Chrome, count only what comes on top of Chrome with an empty page.

Results are in `~/fae-tests/compare.txt`. Tried without a GPU, on the good link: Fae's app, Selkies, KasmVNC
and TigerVNC. Not tried yet: a GPU, Fae in Chrome in this form, and the other links, which need the kernel module `sch_netem`.

### On an NVIDIA GPU

RTX 3060, December 29 and 30, 1080p, Ubuntu 24.04 with GNOME 46 in a container, viewer on the same computer, a good link. **One session
for each**, so small differences mean nothing. The others ran with and without VirtualGL, and this shows both where they differ.
Readings with the pause at the document's end are left out. Scrolling starts at the top each
time since December 30, so that it doesn't happen anymore. The quality is measured with better scaling of the colors than before that,
so it can't be compared with older numbers.

| | App | Chrome | Selkies | KasmVNC | TigerVNC |
|---|---|---|---|---|---|
| Video, frames per second | 60 | 60 | 60 | 52 | 39 |
| Video, Mbit/s | 29 | 29 | 13 to 73 | 74 | 156 |
| Picture, brightness and all colors, dB | 48.6, 45.2 | 48.6, 45.1 | 47.1, 39.1 | 42.9, 40.6 | 48.2, 46.0 |
| Video, server's CPU | 35% | 36% | 25% | 334% | 93% |
| Video, viewer's CPU | 48% | 76% | 52% | 146% | 77% |
| Scrolling, frames per second | 55 | 58 | 13, or black without VirtualGL | 27 | 33, or GNOME crashes with it |
| Scrolling, Mbit/s | 12 | 9 | 66 to 81 | 24 | 77 |
| Scrolling, server's CPU | 26% | 29% | 103% | 118% | 77% |
| Scrolling, viewer's CPU | 30% | 70% | 40% | 52% | 20% |
| A key, median, ms | 10 | 14 | 22, 19 with it | 38, 44 with it | 19, 29 with it |
| Memory of the server, MB | 420 | 430, before the last change | 402 to 517 | 127 to 199 | 77 to 169 |
| Memory of the viewer, MB | 258 | 530 | 573 to 693 | 578 to 878 | 16 to 22 |

Fae was measured again on December 30, after its video for fast connections on NVIDIA GPUs became quicker to decode (CAVLC, no smoothing
of edges). The viewer's CPU before: 63% and 108% for the video, 41% and 82% for scrolling, and 54% and 90% for `gpuvideo`. The picture
measured 0.2 to 0.7 dB better before.

Behind the best: brightness with `gpuvideo` a little, all colors, the server's CPU with the video, the viewer's CPU except for the video in the app,
and memory. The CPU of the server is what the desktop's
display and the product need, without GNOME and the programs. The screen of the viewer has no GPU, so all viewers decode and draw on the CPU.

With `gpuvideo`, mpv draws the same video with OpenGL, as players usually do. One session each, December 30:

| | App | Chrome | Selkies | KasmVNC | TigerVNC |
|---|---|---|---|---|---|
| Frames per second | 60 | 60 | 60 | 51, 15 without VirtualGL | 31, 13 without it |
| Mbit/s | 29 | 29 | 23 to 75, 13 to 73 with it | 69 | 147 |
| Picture, brightness and all colors, dB | 48.4, 45.5 | 48.4, 45.3 | 47.1, 39.2 | 42.6, 40.2 | 48.8, 46.0 |
| Server's CPU | 12% | 13% | 6%, 21% with it | 304% | 75% |
| Viewer's CPU | 42% | 67% | 50% | 132% | 73% |

Where the server's CPU goes there, in two to six sessions of 20 seconds: Fae 8.4%, Xwayland 1.6% and GNOME 2.7%, and for Selkies without VirtualGL
4.1%, Xvfb 1.7% and GNOME 0.3%. Fae's part is spread over many small ones. Two of them were tried without a gain that can be measured: giving
CUDA all three textures at once, and less arithmetic with the time of each block. In the other video, a loop in Xwayland that
sets the alpha of each pixel takes most of the difference. It only runs for windows that have a frame from GNOME.

The viewer's CPU in Chrome with `gpuvideo`, by part, before that change, for Fae and Selkies: decoding 38% and 25%, the page's own work 33% and 2%, putting the window together 10% and
8%. Without a GPU, Fae's page works out the colors itself. Letting Chrome draw the video instead took twice as much of the CPU in a small test. How it is with one isn't known. Chrome can use the GPU on the test
screen (`--use-angle=vulkan`), but has to copy each picture back there, and both get only 18 frames per second. It needs a real screen.

Where the memory goes with `gpuvideo`: of the 286 MB of the desktop's process, 80 MB are NVIDIA's driver, about 40 MB its libraries and others, and
134 MB the heap and other memory of its own, which isn't sorted yet. In the app without a GPU, the imitated one takes 47 MB, and
the libraries of all graphics drivers about 60 MB. Asking `wgpu` for small blocks of memory saved 8 MB of it, and
giving large pieces back to the system at once, as the server did before, 13 MB more.

The desktop's process had 245 MB before anybody connects, and 285 MB with a viewer, which it keeps after the viewer has left. Counted by who asks
for it, NVIDIA's libraries take about 90 MB of the heap. Fae had a picture of 8 MB in the main memory that nothing used while the pictures stay on the
GPU, and eight threads of x264 for the few details of the color, each with its own memory. Without that picture and with two threads it has
232 and 272 MB. Scrolling and typing are as fast as before in two sessions each, with and without a GPU. 4K wasn't measured.

In "cpu", the comparison's container saw the GPU of the computer without its driver, and Xwayland crashed. It hides the GPU now.

The app works out the colors itself since then, exactly instead of roughly. That gave it 0.6 dB in brightness and 0.3 dB for all colors with the
same data, for about 1 point of the CPU.

Tried and left out: finer video on fast connections, with a quantizer of 9 instead of 11 and colors 5 finer instead of 3. It reaches
TigerVNC's picture, with 48.5 and 46.1 dB in the app for `gpuvideo` and 48.9 and 45.8 dB for the other video. But it takes 39 Mbit/s instead
of 29, and the viewer's CPU goes from 43% to 48% and from 48% to 56%.

Tried and left out: one old picture for the decoder instead of three. It saves 14 MB in the app and about 60 MB on the server's GPU, and a film
stays the same, but scrolling needed more data in one session with each viewer. The data for scrolling differs a lot between sessions, so that isn't certain.

Tried without a gain: blending the colors in the page with fewer steps. It took 20% less time by itself, but in the desktop Chrome needed as
much of the CPU as before.

Scrolling in the app was measured with `scripts/compare/wheel.sh`. Before, the wheel scrolled twice as far in the app as elsewhere: 32 Mbit/s and
59%. winit 0.30 takes both the press and the release of a wheel's button for a step, where the screen has real buttons for the wheel, as here.
The app leaves out the release now. An ordinary mouse was never affected. With 240 steps, 240 arrive
from Fae in Chrome, Selkies and TigerVNC too, but 576 from KasmVNC, so its text moves further.

Not known: why the data of Selkies differs so much between readings of the same video, and whether GNOME's crash is what makes it black.

### Still to add to the comparison

These goals are in `PLAN.md`, but `scripts/compare` can't test them yet. In this order:

| Test | What is measured, and the goal | What it needs first |
|---|---|---|
| 4K at 60 frames per second | Video, scrolling and typing as above, for the same products. 60 frames per second | A size other than 1920x1080 in `view.sh`, `video4k.mp4`, and a screen that shows the GPU's memory. On the test screen, Chrome only reached 22.8 frames per second at 4K |
| The whole delay | From a key, a click and a movement of the mouse until the screen changes, on the good link. Less than 20 ms | Clicks and movements in `probe.c`. What the keyboard and the monitor add needs a camera or a light sensor, so say that it is missing |
| 120 frames per second | Frames, dropped frames and delay on a fast local network, where KasmVNC uses QOI | A film with 120 frames per second, and products that are set to that rate |
| A staircase of bandwidth | 50, 10, 2, 0.5, 2, 10 and 50 Mbit/s without a pause, 10 s each: freezes on the way down, and how long the picture takes to be good again on the way up | A link in `link.sh` that goes through them. `bandwidth` lifts the limit between its steps |
| Trouble one at a time | 1% and 5% loss, 30 ms of uneven delay, and round trips of 150 and 250 ms, each alone and then together: freezes, delay of a key, frames, and how readable text is | More steps in `link.sh`. `bad` only has them in turns |
| Office work at 500 kbit/s | Typing and scrolling in LibreOffice Writer and Calc, and opening menus. It has to stay smooth, and text readable | A table for Calc, and menus in `desk.sh` |
| Sunshine with Moonlight | All tests above, on the GPU, with its key delay | `/dev/uinput` for its keys, and a build of Moonlight. The keyboard it makes there belongs to the whole computer, so its keys must be kept away from the desktop outside the container |
| Apollo with Moonlight | The same | As Sunshine. It has builds for Linux, but its virtual display is only for Windows, so it needs a desktop that is already there |
| RustDesk | The same | Its direct access by address, which needs no account and no server. Not tried yet |
| Parsec | None. Its documentation says that it can't share a Linux desktop, only connect from one. It also needs an account | Nothing |
| A viewer on another computer | The good link again, for the load of each side without the other. A Mac will do: all products have a viewer for it, or use Chrome | A program for macOS that does what `probe.c` does on X11: it counts the pictures on the screen and presses keys. macOS asks the person to allow both. The container's ports have to be open to the local network, and both computers should be on a cable |

A product that can't do a test gets a line that says so, and isn't left out.

## On AMD and on Intel

EC2 can't be used for this. In us-west-2 it no longer offers its machines with AMD GPUs (G4ad), and it has none with Intel's.
Any PC with Linux and a graphics chip from AMD or Intel will do, also one inside the processor.

Colfax lends computers over SSH for free, for 7 days, to people it accepts, and only for evaluation: one with a Radeon AI PRO R9700
or a Radeon PRO W7900 (its pages differ), and one with an Intel Arc Pro B70. Their pages don't say whether programs can be installed there.

Azure's NGads V620 has a quarter of a Radeon PRO V620 for about 0.64 dollars an hour, with Ubuntu 24.04 and Microsoft's own build of AMD's
driver. That installs AMF. Whether VA-API can encode there isn't known.

The encoder for these GPUs (`fae-va`) was written without one, so all of it is untested. AMD needs Mesa 26 for Vulkan, and older
versions test VA-API. Intel always tests VA-API. In this order:

1. `cargo test -p fae-va -- --ignored --test-threads=1`: the driver accepts the settings, and OpenGL gets its memory.
2. Whether the video can be decoded, with `scripts/test-gpu.sh`: its colors, sharp text once the screen is still, and only
   the changed rows getting better.
3. How often a picture is encoded again because it was too large, and how long one takes.
4. The frame rate, the delay and the CPU's load next to NVIDIA, at 1080p and 4K.
5. A size that isn't a multiple of 16, and a new size while the desktop runs.
6. Chrome, for WebGL and for decoding video on the GPU. It may need the same start options as on NVIDIA.
7. `fae start --image`, and Vulkan in the desktop.
8. The load in the console. On Intel, nothing is shown.
9. Rocky Linux 8 with the driver packages that have H.264. Red Hat leaves it out of Mesa.
10. A computer with GPUs from two vendors, with `--gpu` for each of them.
11. GNOME and KDE on Wayland, as numbers 18 and 19 above.
12. Suspending an unused desktop, as number 20 above.
