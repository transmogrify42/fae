---
title: Compatibility
description: What works on which system and in which browser, and what has been tested.
---

Features differ between operating systems and browsers. This page lists what works on each of them, and which desktop environments have been tested.

- **Yes**: tested and works.
- **Untested**: built, but not tested yet.
- **No**: not available.

The tests ran on one Linux computer and one Mac, with simulated cameras, microphones and other devices. The Windows app was tested only in Wine, which runs Windows programs on Linux.

## Apps and browsers

Linux, macOS and Windows stand for the Fae app on that system:

| Feature | Linux | macOS | Windows | Chromium | Firefox | Safari |
| --- | --- | --- | --- | --- | --- | --- |
| Picture, keyboard and mouse | Yes | Picture only | Yes, in Wine | Yes | Yes | Untested |
| Sound | Yes | Untested | Untested | Yes | Yes | Untested |
| Microphone | Yes | Untested | Untested | Yes | Yes | Untested |
| Camera | Yes | Untested | Untested | Yes | Yes | Untested |
| Calls | Yes | Untested | Untested | Yes | Untested | Untested |
| Copy and paste text | Yes | Untested | Untested | Yes | Yes | Untested |
| Copy and paste images and rich text | Yes | Untested | Untested | Yes | Untested | Untested |
| Upload and download files | Yes | Untested | Untested | Yes | Yes | Untested |
| Drag and drop files | Yes | Untested | Untested | Yes | Untested | Untested |
| Printing | Yes | Untested | Untested | Yes | Untested | Untested |
| Touch | Yes | No | Untested | Yes | Untested | Untested |
| Single apps with their title, size and closing | Yes | Untested | Untested | Title and icon | Untested | Untested |
| QR code for another device | Yes | Untested | Untested | Yes | Untested | Untested |
| All monitors in full screen | Yes | Untested | Untested | No | No | No |
| Keyboard and zoom for phones and tablets | No | No | No | Yes | Untested | Untested |
| Pens, with pressure | No | No | No | Yes | Untested | Untested |
| Gamepads | Yes | Untested | Untested | Yes | Untested | Untested |
| 3D mice | Yes | Untested | Untested | No | No | No |
| Smart cards | Yes | Untested | Untested | No | No | No |
| Security keys | Yes | Untested | Untested | No | No | No |
| Serial ports | Yes | Untested | Untested | No | No | No |
| USB devices | Yes | Untested | Untested | No | No | No |
| [Channels between programs](/fae/reference/commands/#fae-channel) | Yes | Untested | Untested | No | No | No |

- **Linux:** most tests ran on X11. On Wayland, only the picture, keyboard, mouse, several monitors, and drag and drop were tested.
- **macOS:** the window, shortcuts, full screen and settings of the app were tested, but not with a virtual desktop on a Linux server.
- **Windows:** security keys work only for administrators.
- **Phones and tablets:** the keyboard and zoom were tested only in a simulated phone.
- **Browsers:** the tested versions are Chromium 159 and Firefox 153 ESR.

## Screen readers

A screen reader on the local computer, such as NVDA or VoiceOver, reads the toolbar and the settings, but not the programs in a virtual desktop. Those need a Linux screen reader, such as Orca, in the virtual desktop. Its speech plays on the local computer. This hasn't been tested by people who rely on a screen reader.

## Servers

Virtual desktops run only on Linux. On every system, the [primary screen](/fae/desktops/managing/#primary-screen) of the computer can be shared. In the table, X11 and Wayland stand for the primary screen on Linux:

| Feature | Virtual desktop | X11 | Wayland | Windows | macOS |
| --- | --- | --- | --- | --- | --- |
| Picture, keyboard and mouse | Yes | Yes | Yes | Yes, in Wine | Yes |
| Several monitors | Yes | Untested | Yes | Untested | Untested |
| Sound | Yes | Yes | Yes | Untested | Yes, with macOS 14.6 or later |
| Copy and paste | Yes | Yes | Yes | Yes, in Wine | Yes |
| Upload and download files | Yes | Yes | Yes | Yes, in Wine | Yes |
| Typing with the local keyboard layout | Yes | Yes | Some characters missing | Browsers only | Browsers only |
| Video from the GPU | NVIDIA | NVIDIA, untested | NVIDIA, untested | No | No |
| The monitor is dark and locks afterwards | No monitor | Yes | No | No | No |
| Microphone, camera and other devices | Yes | No | No | No | No |
| Printing | Yes | No | No | No | No |
| Single apps | Yes | No | No | No | No |
| Many people on one computer | Yes | No | No | No | No |

### Desktop environments

GNOME and KDE Plasma run on X11 or on Wayland, depending on the version. A virtual desktop uses X11 if the desktop environment supports both. The Wayland versions were tested only without a GPU.

| Desktop environment | Tested on | Several monitors |
| --- | --- | --- |
| Xfce on X11 | Ubuntu 24.04 | Yes |
| GNOME 46 on X11 | Ubuntu 24.04 | As one wide screen |
| GNOME 50 on Wayland | Ubuntu 26.04 | Yes |
| KDE Plasma 5.27 on X11 | Ubuntu 24.04 | As one wide screen |
| KDE Plasma 6.6 on Wayland | Ubuntu 26.04 | No |

On Wayland, KDE Plasma uses the keyboard layout of the local computer and ignores the one in its own settings. GNOME 50 ignores the first swipe on a touchscreen.

### Primary screen on Windows and macOS

The lock screen can't be seen or unlocked from another computer. On Windows, programs that run as administrator can't be controlled. Sharing from a Mac was tested only with Chrome on the same Mac.
