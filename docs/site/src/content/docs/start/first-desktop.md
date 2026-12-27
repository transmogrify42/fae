---
title: Quick start
description: Start a virtual desktop on a Linux computer, and open it from another one.
---

This page takes you from an installed Fae to a virtual desktop that you can open from anywhere. You need a Linux computer that runs the
desktop, with [Fae and a desktop environment](/fae/start/install/) such as GNOME or Xfce. In the examples, that computer is called
`server`, and your username there is `zoe`. You don't need administrator rights.

## Your first virtual desktop

On the server, in a terminal or over SSH, run:

```sh
fae start
```

The first time, Fae asks how you want to sign in when you connect from another computer. If you aren't sure, choose a password. It is
for Fae only, so it should be a different one from that of your account.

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

If several desktop environments are installed and you aren't using one already, Fae also asks which one you want. It remembers your
answers, so the next `fae start` asks nothing.

You can close the terminal now. The virtual desktop keeps running.

## Connecting with the app

Type the address that `fae start` printed into a terminal:

```sh
fae server:32
```

Or open the Fae app and enter `server:32` there:

![The start window of the app, with a field for an address or a link.](../../../assets/connect.webp)

Fae asks for your username and password. The next time, it recognizes your computer and connects right away. If your username on the server
is different from the one on this computer, put it in front, such as `fae zoe@server:32`.

If you chose PKI, tell the app where your certificate is:

```sh
fae connect server:32 --certificate me.pem   # in a file
fae connect server:32 --smart-card           # on a smart card
```

The app may show you a fingerprint the first time that you connect to a server. It protects you from a computer that only pretends to be
yours. Run `fae service status` on the server, and continue if it prints the same one.

## Connecting with a browser

On a computer, phone or tablet where Fae isn't installed, open `https://server:8032`. The port is always 8000 plus the number of the virtual desktop, so
desktop 5 is at port 8005.

The browser warns you about the server's certificate, because Fae has made it itself. You can continue, or
[use a certificate that browsers trust](/fae/administration/server/certificates/).

Once you are connected on one device, you can also bring in your phone without typing anything. Open the settings, choose **Show code**
next to **Another device**, and scan the code.

## The panel

The virtual desktop fills the window. Everything that belongs to Fae itself is in a panel at the top edge: move the pointer there and it opens,
with the settings, files, chat and more. For full screen, press <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Enter</kbd>, or
<kbd>Ctrl</kbd> <kbd>Command</kbd> <kbd>F</kbd> on a Mac.

When you are done, just close the window. Your programs stay open, and you find them as you left them.

## Connection problems

The server's firewall is the usual reason. It has to allow port 8032 for desktop 32, for UDP and TCP.
[Troubleshooting](/fae/troubleshooting/#you-cant-connect) shows how to open it, and what to do if only SSH gets through.
