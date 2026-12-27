---
title: Managing virtual desktops
sidebar:
  label: Managing desktops
description: Start virtual desktops, come back to them, protect them and end them.
---

You can manage virtual desktops from the command line or from a graphical interface, on the computer in front of you or on a remote one. The `fae` command does everything described here. The Fae app and the browser cover the two most common tasks, opening a virtual desktop and starting a new one.

The first sections explain how to start, open, find and stop your virtual desktops. The later ones explain how to open one where you can't sign in, protect it with a password, and connect to a computer's primary screen.

## Starting

Start a virtual desktop and give it a name, such as `work`:

```sh
fae start :work
```

The name is optional. Without one, use the number that `fae start` shows, such as 32, in place of the name in the commands on this page.

## Opening

Open a virtual desktop by its name. From another computer, put the name of the computer it runs on in front:

```sh
fae :work          # on the same computer
fae server:work    # from another computer
```

In the Fae app, type the same address and choose **Connect**:

![The address field in the Fae app. Type server:work to open a virtual desktop, or server to see all of yours.](../../../assets/address.webp)

## Listing virtual desktops

`fae list` shows the virtual desktops on the computer where you run it.

To see them from another computer, type only `server` in the Fae app, or open `https://server:8443` in a browser. You can then open one or start another:

![The list of virtual desktops. Choose work or simulation to open it, or New desktop to start another one.](../../../assets/list.webp)

The list appears if you have at least two. A single virtual desktop opens right away, and if you have none, a new one starts.

## Stopping

Closing the window leaves the virtual desktop running. To stop it, save your work and log out from its menu, or run:

```sh
fae stop work
```

Restarting the computer stops all of its virtual desktops.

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
