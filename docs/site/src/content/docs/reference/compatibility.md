---
title: Compatibility
description: Features by client and by host, and what has been tested.
---

This page shows which of Fae's features work on which system and in which browser, so that you can check before you rely on one. Fae is new, and not everything has
been tried everywhere.

The results come from one Linux computer and one Mac. The Windows app has run only in Wine. Cameras, microphones and
other devices were simulated. [The plan](https://github.com/transmogrify42/fae/blob/main/docs/PLAN.md) says how each was tested, and its limits.

- **Yes**: it was run and works.
- **Untested**: it is built, but nobody has run it there.
- **No**: it can't work there, or isn't built.

## Apps and browsers

| Feature | Linux | macOS | Windows | Chromium | Firefox | Safari |
| --- | --- | --- | --- | --- | --- | --- |
| Picture, keyboard and mouse | Yes | Picture only, the rest untested | Yes, in Wine | Yes | Yes | Untested |
| Sound | Yes | Untested | Untested | Yes | Yes | Untested |
| Microphone | Yes | Untested | Untested | Yes | Yes | Untested |
| Camera | Yes | Untested | Untested | Yes | Yes | Untested |
| Calls | Yes | Untested | Untested | Yes | Untested | Untested |
| Copy and paste text | Yes | Untested | Untested | Yes | Yes | Untested |
| Copy and paste rich text and images | Yes | Untested | Untested | Yes | Untested | Untested |
| Upload and download files | Yes | Untested | Untested | Yes | Yes | Untested |
| Drop files on the virtual desktop | Untested | Untested | Untested | Yes | Untested | Untested |
| Printing | Yes | Untested | Untested | Yes | Untested | Untested |
| Touch | Yes | No | Untested | Yes | Untested | Untested |
| Single apps with their title, size and closing | Yes | Untested | Untested | Title and icon | Untested | Untested |
| A code for another device | Yes | Untested | Untested | Yes | Untested | Untested |
| All monitors in full screen | Yes | Untested | Untested | No | No | No |
| Keyboard and zoom for phones and tablets | No | No | No | Yes, emulated | Untested | Untested |
| Pens, with pressure | No | No | No | Yes | Untested | Untested |
| Gamepads | Yes | Untested | Untested | Yes | Untested | Untested |
| 3D mice | Yes | Untested | Untested | No | No | No |
| Smart cards | Yes | Untested | Untested | No | No | No |
| Security keys | Yes | Untested | Administrators only, untested | No | No | No |
| Serial ports | Yes | Untested | Untested | No | No | No |
| USB devices | Yes | Untested | Untested | No | No | No |
| [Channels between programs](/fae/reference/commands/#fae-channel) | Yes | Untested | Untested | No | No | No |

The first three columns are Fae's own client. On Linux it ran on X11. On Wayland, only the picture, keyboard, mouse
and several monitors were tried, and dropping files can't work there yet. On macOS, it only watched the desktop of the
same Mac. Its window, shortcuts, full screen and settings work. No Linux desktop was at hand, so nobody has typed
into one from a Mac, or copied, or listened. Chromium was version 159, and Firefox was
153 ESR.

## Operating systems

The first column is for virtual desktops, which run on Linux only. The others are for
[sharing the computer's primary screen](/fae/desktops/managing/#sharing-the-computers-primary-screen).

| Feature | Virtual desktop | X11 | Wayland | Windows | macOS |
| --- | --- | --- | --- | --- | --- |
| Picture, keyboard and mouse | Yes | Yes | Yes | Yes, in Wine | Yes |
| Several monitors | Yes | Untested | Yes | Untested | Untested |
| Sound | Yes | Yes | Yes | Untested | Yes, with macOS 14.6 or later |
| Copy and paste | Yes | Yes | Yes | Yes, in Wine | Yes |
| Upload and download files | Yes | Yes | Yes | Yes, in Wine | Yes |
| Typing with your own layout | Yes | Yes | Some characters missing | Browsers only | Browsers only |
| Video from the GPU | NVIDIA | NVIDIA, untested | NVIDIA, untested | No | No |
| The monitor is dark and locks afterwards | No monitor | Yes | No | No | No |
| Microphone, camera and other devices | Yes | No | No | No | No |
| Printing | Yes | No | No | No | No |
| Single apps | Yes | No | No | No | No |
| Many people on one computer | Yes | No | No | No | No |

On Windows and macOS, Fae is a normal program of whoever is signed in. It can't see or unlock the lock screen.
The Mac was only used from Chrome on the same Mac, not from another computer.
Windows doesn't let it use the windows of administrators, or their questions.
