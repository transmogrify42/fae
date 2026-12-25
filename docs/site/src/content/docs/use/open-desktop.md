---
title: Share a computer's own desktop
description: Reach the desktop that is already open on a Linux, Windows or macOS computer.
sidebar:
  order: 7
---

## Linux

```sh
fae start :0
fae url :0
```

- **X11**: the monitor goes dark while you are connected, and the computer's own mouse and keyboard are off. The screen locks
  when you leave. `--keep-monitor` leaves the monitor on.
- **Wayland**: the monitor stays on, and you can't see or unlock the lock screen. GNOME works without a question. Other
  desktops, such as KDE, ask for permission at the monitor the first time. They need PipeWire and a portal that allows remote
  control.

## Windows and macOS

Open a terminal at the computer itself, not over SSH:

```sh
fae start
fae url
```

The monitor stays on. macOS asks for permission to record the screen and to control the computer. Allow both for your terminal
under **Privacy & Security** in System Settings, and then open the terminal again.

## Wake a sleeping computer

The app wakes a computer that you have connected to before. Turn on Wake-on-LAN on that computer. Both computers have to be in
the same network.
