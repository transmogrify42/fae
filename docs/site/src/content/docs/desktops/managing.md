---
title: Managing virtual desktops
sidebar:
  label: Managing desktops
description: Start, open, leave and end virtual desktops.
---

Closing the window doesn't close a virtual desktop. Your programs stay open and keep working, so a long calculation continues while you are away. The next time you connect, everything is where you left it.

You can have several virtual desktops, for example to keep two projects apart.

## Starting

Run this in a terminal:

```sh
fae start :work
```

`work` is a name that you choose. You need it to open the virtual desktop. If you run only `fae start`, you get a number instead, such as 32, and can use it in place of a name in all commands on this page.

If several desktop environments are installed, add the command that starts the one you want:

```sh
fae start :work -- startplasma-x11
```

## Opening

In the Fae app, enter the name of the computer and the name of the virtual desktop, or use a terminal:

```sh
fae server:work
```

If you don't remember the name, enter only `server`. In a browser, open `https://server:8443`. You then see all your virtual desktops, and can also start a new one:

![The list of virtual desktops. Choose work or simulation to open it, or New desktop to start another one.](../../../assets/list.webp)

## Leaving and ending

To leave, close the window. When you no longer need the virtual desktop, end it. This closes all its programs, so save your work first.

| What you do | What happens |
| --- | --- |
| Close the window, or lose the connection | Everything stays open |
| Log out in the virtual desktop's own menu | The virtual desktop ends |
| Run `fae stop work` | The virtual desktop ends, also if you can't open it any more |
| Restart the computer | All its virtual desktops end |

To see what is still running, use `fae list`.

## Passwords

If a virtual desktop contains something confidential, you can protect it with a password of its own:

```sh
fae password work
```

You then need two things to open it: your normal sign-in and this password. The same is true for everyone you [share it with](/fae/collaboration/sharing/). To remove the password, run `fae password work --remove`.

## One-time links

With a one-time link, you can open a virtual desktop on a computer where you can't sign in, for example because your SSH key isn't on it:

```sh
fae url work             # for the Fae app
fae url work --browser   # for a browser
```

Send the link to yourself and open it within a day. It works for one computer. On that computer, you can open this virtual desktop again later, but none of your others.

:::caution
Whoever opens the link first can do everything that you can. To let someone else in, [share the virtual desktop](/fae/collaboration/sharing/) instead.
:::

## Primary screen

Fae can also show you the real screen of a computer, with the programs that are already open on it. You can use this to continue at home with what you started at the office.

**On Linux,** the screen has the number 0. Run the first command on the office computer, also over SSH, and the second one at home:

```sh
fae start :0
fae office-pc:0
```

**On Windows and macOS,** run these commands on the office computer before you leave, and open the link at home:

```sh
fae start
fae url
```

The first time, macOS and some Linux desktops, such as KDE, ask for permission on the screen of the office computer. Do this while you are still there.

:::caution[Others can see your screen]
On Windows, macOS and Linux with Wayland, the monitor in the office shows everything that you do, and you have to leave the computer unlocked. On Linux with X11, the monitor stays dark, and the computer is locked when you disconnect.
:::
