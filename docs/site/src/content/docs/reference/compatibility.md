---
title: Compatibility
description: What works on which system and in which browser, and what has been tested.
---

Fae is new, and not everything has been tested on every system yet. The best tested are the app on Linux and the browser Chromium. If you need a certain feature on another system, look it up in these tables first.

- **Yes** means that it was tested and works.
- **Untested** means that it should work, but nobody has tried it yet.
- **No** means that it isn't available.

The tests ran on one Linux computer and one Mac, and with simulated cameras, microphones and other devices. The Windows app was tested only with Wine, which runs Windows programs on Linux. [The project's plan](https://github.com/transmogrify42/fae/blob/main/docs/PLAN.md) describes each test.

## Apps and browsers

The columns Linux, macOS and Windows are for the Fae app on your own computer:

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

Some details:

- **Linux:** most tests ran with X11. With Wayland, only the picture, keyboard, mouse, several monitors, and drag and drop were tested.
- **macOS:** the window, shortcuts, full screen and settings of the app work. It hasn't been tested with a virtual desktop on a Linux server.
- **Windows:** security keys only work for administrators.
- **Phones and tablets:** the keyboard and zoom were tested only in a simulated phone.
- **Browsers:** the versions were Chromium 159 and Firefox 153 ESR.

## Screen readers

The screen reader on your own computer, such as NVDA or VoiceOver, can read the toolbar and the settings, but not the programs in a virtual desktop. For these, run a Linux screen reader such as Orca in the virtual desktop. You hear it from your own speakers. Nobody who relies on a screen reader has tested this yet.

## Servers

Virtual desktops need Linux. On the other systems, you can only [share the primary screen](/fae/desktops/managing/#primary-screen) of the computer. X11 and Wayland are the two kinds of screens on Linux:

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

### Desktop environments

These desktop environments were tested in virtual desktops. The two on Wayland were only tested without a GPU:

| Desktop environment | System | Several monitors |
| --- | --- | --- |
| GNOME 50 on Wayland | Ubuntu 26.04 | Yes |
| GNOME 46 on X11 | Ubuntu 24.04 | As one wide screen |
| KDE Plasma 6.6 on Wayland | Ubuntu 26.04 | No |
| KDE Plasma 5.27 on X11 | Ubuntu 24.04 | As one wide screen |
| Xfce on X11 | Ubuntu 24.04 | Yes |

KDE Plasma on Wayland ignores the keyboard layout in its own settings, and uses the layout of the local computer instead. GNOME 50 ignores the first swipe on a touchscreen.

### Shared screens

On Windows and macOS, you can't see or unlock the lock screen. On Windows, you also can't use windows of programs that run as administrator. The Mac was tested only with Chrome on the same Mac.
