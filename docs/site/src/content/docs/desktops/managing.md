---
title: Managing virtual desktops
sidebar:
  label: Managing desktops
description: Start, name, list, protect and stop virtual desktops.
---

A virtual desktop keeps running when you disconnect. Start one for each project, leave your programs open, and come back to them from any
computer.

In the examples, `server` is the computer that runs your virtual desktops. If you haven't set it up yet, follow the
[quick start](/fae/start/first-desktop/).

## Starting and stopping

On the server:

```sh
fae start      # prints the number, such as 32
fae stop 32
```

Save your work before you stop a virtual desktop or restart the server. Both close every program in it.

To use a different desktop environment than usual, add its command, such as `fae start -- startxfce4`.

## Names

With several virtual desktops, names are easier to remember than numbers:

```sh
fae start :work     # on the server
fae server:work     # on your own computer
```

The name works everywhere that the number does, such as `fae stop work`.

## Listing virtual desktops

If you don't remember what is running, connect without a name:

```sh
fae connect server
```

Choose a virtual desktop to open it, or start a new one. In a browser, go to `https://server:8443`.

![A page with the virtual desktops work and simulation, and a button for a new one.](../../../assets/list.webp)

On the server itself, use `fae list`.

## One-time links

To connect from a computer that doesn't have your SSH key or certificate, make a link on the server:

```sh
fae url 32 --browser
```

Open it on the other computer within a day. It works once. Without `--browser`, it opens in the Fae app.

Keep the link to yourself, because whoever opens it can use your virtual desktop as you. To invite someone else,
[share it](/fae/collaboration/sharing/) instead.

## Passwords

For confidential work, add a password that everyone has to enter after they sign in, including you:

```sh
fae password 32
```

To remove it, run `fae password 32 --remove`.

## Primary screen

Left something open at the office? You can use the computer's own screen from home, with everything that is open on it.

On Linux, run this on that computer, or over SSH:

```sh
fae start :0
fae url :0
```

On Windows and macOS, run this on the computer before you leave:

```sh
fae start
fae url
```

Open the link that you get on your computer at home.

Try it once while you are still at the computer. macOS and some Linux desktops, such as KDE, ask for permission on the screen the first time. On
a Mac, allow your terminal under **Privacy & Security** in System Settings, for the screen recording and for controlling the computer, and then open
the terminal again.

On Windows, macOS and Linux with Wayland, leave the computer unlocked, because you can't unlock it from home. The monitor stays on, so people
in the office can see what you do. On Linux with X11, the monitor is dark while you are connected, and the screen locks when you leave.
