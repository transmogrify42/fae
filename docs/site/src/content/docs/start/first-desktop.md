---
title: Quick start
description: Start a virtual desktop on a Linux computer, and open it from another one.
---

In a few minutes, you have a Linux desktop that you can open from anywhere, and that keeps running when you close your laptop. You need a Linux computer to run it on, with [Fae and a desktop environment](/fae/start/install/) such as GNOME or Xfce. In the examples, that computer is called
`server`, and your username there is `zoe`. You don't need administrator rights.

## Your first virtual desktop

On the server, in a terminal or over SSH, run:

```sh
fae start
```

The first time, choose how you want to sign in when you connect from another computer. If you aren't sure, take a password. It is only for your virtual desktops, so don't use the one
of your account.

```text
Choose how to sign in to Fae:

  1  OAuth
  2  PKI
  3  Username and password
  4  SSH key

Sign in with: 3
Password for zoe:
The same again:

Started GNOME on :32

Connect from another computer:

  fae server:32
```

If several desktop environments are installed, you may also have to choose one. You do all of this only once.

You can close the terminal now. The virtual desktop keeps running.

## Connecting with the app

Type the address that `fae start` printed into a terminal:

```sh
fae server:32
```

Or open the Fae app and enter `server:32` there:

![The start window of the app, with a field for an address or a link.](../../../assets/connect.webp)

Enter your username and password. The next time, you are connected right away. If your username on the server
is different from the one on this computer, put it in front, such as `fae zoe@server:32`.

If you chose PKI, name your certificate:

```sh
fae connect server:32 --certificate me.pem   # in a file
fae connect server:32 --smart-card           # on a smart card
```

You may see a fingerprint the first time that you connect to a server. It protects you from someone else's computer that pretends to be yours. Run `fae service status` on the
server, and continue if the two fingerprints are the same.

## Connecting with a browser

On a computer, phone or tablet where Fae isn't installed, open `https://server:8032`. The port is always 8000 plus the number of the virtual desktop, so
desktop 5 is at port 8005.

You see a warning about the server's certificate the first time. You can continue, or
[use a certificate that browsers trust](/fae/administration/server/certificates/).

Once you are connected on one device, you can also bring in your phone without typing anything. Open the settings, choose **Show code**
next to **Another device**, and scan the code.

## The panel

Move the pointer to the top edge of the window to open the panel, with the settings, whiteboard, files and more:

![A virtual desktop in a browser, with the panel open at the top edge.](../../../assets/desktop.webp)

For full screen, press <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Enter</kbd>, or
<kbd>Ctrl</kbd> <kbd>Command</kbd> <kbd>F</kbd> on a Mac.

When you are done, just close the window. Your programs stay open, and everything is as you left it when you come back.

## Connection problems

If you can't connect, allow port 8032 for desktop 32 in the server's firewall, for UDP and TCP.
[Troubleshooting](/fae/troubleshooting/#you-cant-connect) shows how to open it, and what to do if only SSH gets through.
