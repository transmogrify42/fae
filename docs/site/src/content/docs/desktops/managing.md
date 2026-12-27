---
title: Managing virtual desktops
sidebar:
  label: Managing desktops
description: Start, open, shut down and protect virtual desktops from the command line, the app or a browser.
---

You can manage virtual desktops with the `fae` command in a terminal, or with the Fae app or a browser. The command does everything on this page, and works over SSH as well as on the computer itself. The app and the browser are more convenient for opening virtual desktops and starting new ones, especially from another computer.

| Task | Command line | App or browser |
| --- | --- | --- |
| [Start a virtual desktop](#starting) | `fae start :work` | Choose **New desktop** |
| [Open it](#opening) | `fae :work`, or `fae server:work` from another computer | Choose it from the list |
| [See what's running](#opening) | `fae list` | Connect to `server` |
| [Shut it down](#shutting-down) | `fae stop work` | Log out inside the virtual desktop |
| [Protect it with a password](#passwords) | `fae password work` | Not available |
| [Create a one-time link](#one-time-links) | `fae url work` | Not available |
| [Share a computer's own screen](#primary-screen) | `fae start :0` | Not available |

In these examples, `work` is the name of a virtual desktop and `server` is the name of the computer it runs on.

## Starting

Give each virtual desktop a name when you start it, so that you can tell them apart later:

```sh
fae start :work
```

Without a name, it gets a number such as 32, which you can use in place of a name in every command.

A new virtual desktop uses the desktop environment that's installed on the computer. If there's more than one, add the command that starts the one you want, such as this one for KDE Plasma:

```sh
fae start :work -- startplasma-x11
```

## Opening

If you know the name of a virtual desktop, you can go straight to it:

```sh
fae :work          # on the same computer
fae server:work    # from another computer
```

You can also type `server:work` into the Fae app.

If you don't remember the name, connect to the computer without one. Type `server` into the app, or go to `https://server:8443` in a browser. When you have more than one virtual desktop, you can choose from a list:

![The list of virtual desktops. Choose work or simulation to open it, or New desktop to start another one.](../../../assets/list.webp)

With only one, it opens right away, and with none, a new one starts.

## Shutting down

Closing the window only disconnects you, and your programs keep running. To shut the virtual desktop down, log out from its own menu or run:

```sh
fae stop work
```

This closes all the programs in it, so save your work first. Restarting the computer shuts down all of its virtual desktops too.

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
