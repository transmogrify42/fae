---
title: Managing virtual desktops
sidebar:
  label: Managing desktops
description: Start, open, leave and end virtual desktops.
---

A virtual desktop stays open until you shut it down. You can close its window in the middle of a long calculation, and the calculation carries on until you come back to check the result. You can also keep several virtual desktops running side by side, so that each project has its own windows and programs.

## Starting

To start a virtual desktop, open a terminal and give it a name:

```sh
fae start :work
```

The name is how you'll find it again, so pick something that tells you what it's for. If you leave it out, Fae assigns a number such as 32, which you can use anywhere this page uses a name.

A new virtual desktop runs the desktop environment that's installed on the computer. If there's more than one, add the command that starts the one you want. This example starts KDE Plasma:

```sh
fae start :work -- startplasma-x11
```

## Opening

To open a virtual desktop, type its address into the Fae app or put it after `fae` in a terminal. The address is made up of the computer's name and the name you chose:

```sh
fae server:work
```

If you can't remember what you called it, leave the name out and connect to the computer itself with `fae connect server`, or go to `https://server:8443` in a browser. Fae then lists everything you have running there. You can also start a new virtual desktop from the list, without using a terminal:

![The list of virtual desktops. Choose work or simulation to open it, or New desktop to start another one.](../../../assets/list.webp)

## Closing and shutting down

When you close the window, only the window goes away. The virtual desktop and all its programs keep running, and the same is true if you lose your connection.

To shut a virtual desktop down, log out from its own menu, just as you would on any Linux computer. If you can't open it, or don't want to, you can do the same from a terminal:

```sh
fae stop work
```

Either way, its programs close too, so save your work first. Restarting the computer also shuts down every virtual desktop on it. Run `fae list` beforehand if you aren't sure what's still open.

## Passwords

If you're working on something confidential, you can give a virtual desktop a password of its own:

```sh
fae password work
```

From then on, nobody can open it with a normal sign-in alone. You'll be asked for the password as well, and so will anyone you've [shared it with](/fae/collaboration/sharing/). When you no longer need it, remove it with `fae password work --remove`.

## One-time links

A one-time link lets you open a virtual desktop without signing in. It's useful when you're at a computer that doesn't have your SSH key or certificate. Create the link before you go, and choose whether it should open in the Fae app or in a browser:

```sh
fae url work             # opens in the Fae app
fae url work --browser   # opens in a browser
```

The link expires after a day and only works on the first computer that opens it. That computer can then come back to this virtual desktop whenever you like, but it can't open any of your others.

:::caution
Whoever opens the link gets in as you and can do everything you can, so keep it to yourself. If you want to let someone else in, [share the virtual desktop](/fae/collaboration/sharing/) instead.
:::

## Primary screen

Fae can also connect you to the screen that's physically attached to a computer. If you left a document open at the office, for example, you can pick it up from home exactly as it was.

How you set this up depends on the office computer:

- **Linux:** the attached screen is always number 0. Run `fae start :0` on the office computer, which also works over SSH. Then connect from home with `fae office-pc:0`, using that computer's name.
- **Windows and macOS:** before you leave the office, run `fae start` and then `fae url` to create a link. Open the link when you get home.

macOS and some Linux desktops, such as KDE, ask for permission the first time, and you can only answer on the office computer itself. It's worth trying it out once before you rely on it.

:::caution[People in the office may see your screen]
On Windows, macOS and Linux with Wayland, the office monitor shows everything you do, and the computer has to stay unlocked while you're away. On Linux with X11, the monitor goes dark while you're connected, and the computer locks itself when you disconnect.
:::
