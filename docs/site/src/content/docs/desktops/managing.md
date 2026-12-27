---
title: Managing virtual desktops
sidebar:
  label: Managing desktops
description: Start virtual desktops, come back to them, protect them and end them.
---

You can manage virtual desktops from the command line or from a graphical interface, on the computer in front of you or on a remote one. The `fae` command does everything described here. The Fae app and the browser cover the two most common tasks, opening a virtual desktop and starting a new one.

The first sections explain how to start, stop, name and find your virtual desktops. The later ones explain how to open one where you can't sign in, protect it with a password, and connect to a computer's primary screen.

## Starting and stopping

To start a virtual desktop, run:

```sh
fae start
```

Each one gets a number, such as 32, which you use to open it. From another computer, add the name of the computer it runs on, here `server`:

```sh
fae :32          # on the same computer
fae server:32    # from another computer
```

To leave the virtual desktop running, just close the window. To end the virtual desktop with all its programs, save your work and log out from its menu, or run:

```sh
fae stop 32
```

Restarting the computer also ends all of its virtual desktops, so save your work first.

## Names

With more than one virtual desktop, give each a name, so that you don't have to remember numbers:

```sh
fae start :work
```

Then use the name in place of the number:

```sh
fae :work          # on the same computer
fae server:work    # from another computer
fae stop work
```

## Listing virtual desktops

To see what you have running, use `fae list`.

From another computer, connect without a number or name:

```sh
fae connect server
```

If you have more than one virtual desktop, you can choose from a list, or start a new one. In a browser, you get the same list at `https://server:8443`.

![The list of virtual desktops. Choose work or simulation to open it, or New desktop to start another one.](../../../assets/list.webp)

## One-time links

Sometimes you want to connect from a computer where you can't sign in, for example because your SSH key or certificate isn't on it. Make a link before you go:

```sh
fae url work             # opens in the Fae app
fae url work --browser   # opens in a browser
```

Open the link within a day. It works only once, but from then on, you can open that virtual desktop on that computer whenever you want. That computer can't be used to open your other virtual desktops.

Anyone who opens the link can use your virtual desktop as you, so don't pass it on. To let other people in, [share the virtual desktop](/fae/collaboration/sharing/).

## Passwords

You can lock a virtual desktop with an extra password, for example one with confidential work in it:

```sh
fae password work
```

Everyone has to enter this password after signing in, including you and the people you share the virtual desktop with. To remove it, run `fae password work --remove`.

## Primary screen

You can also open what is on a computer's own screen, for example to use your work computer from home. You see the programs that are already open on it.

If the work computer runs Linux, its screen is number 0. Start sharing it on the work computer or over SSH, and then open it at home:

```sh
fae start :0         # on the work computer
fae work-pc:0        # at home, with the name of the work computer
```

If it runs Windows or macOS, make a link on the work computer before you leave, and open the link at home:

```sh
fae start
fae url
```

On macOS and some Linux desktops, such as KDE, you have to allow this on the screen of the work computer the first time.

While you are connected, people in the office may see what you do on the monitor:

| Work computer | Its monitor | Before you leave |
| --- | --- | --- |
| Linux with X11 | Dark, and locked when you disconnect | Nothing to do |
| Linux with Wayland | Shows everything that you do | Leave the computer unlocked |
| Windows and macOS | Shows everything that you do | Leave the computer unlocked |
