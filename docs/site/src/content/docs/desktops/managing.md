---
title: Managing virtual desktops
sidebar:
  label: Managing desktops
description: Start, name, list and stop virtual desktops, and reach all of them at one address.
---

A virtual desktop is a complete desktop, with its own windows and programs, that runs on a computer without needing a monitor there. You start it
with `fae start`, and then open it from wherever you are. It keeps running when you disconnect, until you stop it or the computer restarts.

You can have several on one computer, for example one for each project. This page covers looking after them: starting and stopping, giving them names,
finding them again, and protecting them with a password. It also shows how to share the computer's primary screen. If you haven't
started a virtual desktop yet, begin with the [quick start](/fae/start/first-desktop/).

## Starting and stopping

Run these on the computer that has the virtual desktops:

```sh
fae start          # with the next free number
fae start :40      # with a number of your choice
fae stop 40        # ends it and every program in it
```

Fae starts the desktop environment that is installed. If you want another program instead, put it at the end, such as
`fae start -- xterm`.

## Names

A name is easier to remember than a number. You can use it wherever the number would go:

```sh
fae start :work
fae server:work
```

The virtual desktop still gets the next free number. To choose that too, run `fae start :40 --name work`.

On the computer that has the virtual desktop, `fae connect work` is enough.

## Listing your virtual desktops

On the computer that has them, this prints the number, name and size of each of your virtual desktops:

```sh
fae list
```

From another computer, connect without a name or number. Fae then shows you the same list. You can open a virtual desktop there, or start a new one:

```sh
fae connect server
```

In a browser, open `https://server:8443`.

## The Fae service

A small service that belongs to you shows the list of your virtual desktops to other computers, and lets you open them by name. `fae start` starts it, so there is
nothing to set up. If you ever need to look after it:

```sh
fae service status
fae service stop
fae service start
```

While it is stopped, your virtual desktops keep running, and you can still open them by number. After an update of Fae, stop it and start it again.

If port 8443 is taken, because someone else on the same computer uses Fae too, choose another one. You then need it in the address:

```sh
fae service start --port 9443
fae connect fae://server:9443/work
```

After the computer restarts, the service comes back with your next `fae start`. To have it there right away, run `crontab -e` and add
this line, with the full path to `fae`:

```text
@reboot $HOME/.local/bin/fae service start
```

Some computers end all your programs when you sign out. Then ask an administrator to run `loginctl enable-linger zoe`, with your
username.

## One-time links

A one-time link opens one of your virtual desktops without signing in. Use it when you are at a computer that doesn't have your SSH key or your certificate. Make
the link on the server, and open it at that computer:

```sh
fae url 32             # opens in the app
fae url 32 --browser   # opens in a browser
```

The link works once, within a day, and tells Fae that you are the one who opened it. That computer can come back to this virtual desktop later, but
can't open your others. Don't pass the link on, because whoever opens it is you as far as Fae knows. To let someone else in,
[share the desktop](/fae/collaboration/sharing/).

## Passwords

If a virtual desktop has something sensitive in it, you can give it a password of its own:

```sh
fae password 32
fae password 32 --remove
```

Everyone has to enter it when they connect, after they have signed in, and so do you. Fae doesn't ask again after a short loss of the
network.

## Sharing the computer's primary screen

Fae can also share the computer's primary screen, the one that you see when you sit in front of it, instead of a virtual desktop. From home, for example, you can
continue in the programs that you left open on your computer in the office.

**On Linux**, it is number 0:

```sh
fae start :0
fae url :0
```

What people at the computer see depends on its display system, which `echo $XDG_SESSION_TYPE` prints:

- With **X11**, the monitor is dark while you are connected, and the mouse and keyboard there do nothing. The screen locks when you leave. To
  help someone who sits there, add `--keep-monitor`, and it stays on.
- With **Wayland**, the monitor stays on, and you can't see or unlock the lock screen. GNOME works without a question. Others, such as
  KDE, ask for permission on the monitor the first time, so someone has to be there.

**On Windows and macOS**, open a terminal at the computer itself, because this doesn't work over SSH:

```sh
fae start
fae url
```

The monitor stays on. On a Mac, allow your terminal to record the screen and to control the computer, in System Settings under
**Privacy & Security**, and then open the terminal again.

The app can also wake a computer that it has connected to before. Turn on Wake-on-LAN there. Both computers have to be in the same
network.
