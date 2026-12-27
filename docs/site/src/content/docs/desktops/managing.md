---
title: Managing virtual desktops
sidebar:
  label: Managing desktops
description: Start virtual desktops, come back to them, protect them and end them.
---

A virtual desktop runs on a server, which can be any Linux computer with [Fae installed](/fae/start/install/), and keeps running until you end it. Close the window or
turn off your own computer, and your programs still run on the server. When you connect again, from any computer, everything is as you left it.

You can have several virtual desktops at once, for example one for each project.

## Starting and stopping

Start a virtual desktop in a terminal on the server, or over SSH:

```sh
fae start
```

Each one gets a number, such as 32. On your own computer, open it with the name of the server and the number:

```sh
fae server:32
```

To leave the virtual desktop running, just close the window. To end the virtual desktop with all its programs, save your work and log out from its menu, or run this on the server:

```sh
fae stop 32
```

A restart of the server also ends all virtual desktops, so save your work before one.

## Names

With more than one virtual desktop, give each a name, so that you don't have to remember numbers:

```sh
fae start :work
```

Then use the name in place of the number:

```sh
fae server:work    # on your own computer
fae stop work      # on the server
```

## Listing virtual desktops

If you don't remember what you left running, connect without a number or name:

```sh
fae connect server
```

You see your virtual desktops on that server, and can start another one without a terminal. In a browser, you get the same list at `https://server:8443`.

![The list of virtual desktops on a server. Choose work or simulation to open it, or New desktop to start another one.](../../../assets/list.webp)

On the server, `fae list` also shows their numbers.

## One-time links

Sometimes you want to connect from a computer where you can't sign in, for example because your SSH key or certificate isn't on it. Make a link on the server:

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
