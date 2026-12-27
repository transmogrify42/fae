---
title: Managing virtual desktops
sidebar:
  label: Managing desktops
description: Start virtual desktops, come back to them, protect them and end them.
---

Give each of your projects its own virtual desktop, with its own windows and programs. When you want to work on something else, close the window and open another virtual desktop. The first one keeps running, so when you come back, everything is as you left it.

## Starting and stopping

Start a virtual desktop in a terminal:

```sh
fae start
```

You get the address that you open it with, such as `server:32`. It consists of the name of the computer and the number of the virtual desktop:

```sh
fae server:32
```

When you close the window, the virtual desktop keeps running. To end it with all its programs, log out from its menu, or use its number:

```sh
fae stop 32
```

Save your work first. Do the same before you restart the computer, because this ends all virtual desktops.

## Names

With more than one virtual desktop, give each a name, so that you don't have to remember numbers:

```sh
fae start :work
```

Then use the name in place of the number:

```sh
fae server:work
fae stop work
```

## Listing virtual desktops

If you don't remember what you left running, leave out the name:

```sh
fae connect server
```

You see all your virtual desktops, and can open one or start another. In a browser, you get the same list at `https://server:8443`.

![The list of virtual desktops. Choose work or simulation to open it, or New desktop to start another one.](../../../assets/list.webp)

In a terminal, `fae list` shows them with their numbers.

## One-time links

Sometimes you want to connect from a computer where you can't sign in, for example because your SSH key or certificate isn't on it. Make a link:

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
