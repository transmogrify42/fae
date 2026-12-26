---
title: Start your first desktop
description: Start a desktop, open it, and find it again later.
sidebar:
  order: 2
---

You need Fae and a desktop environment on the same Linux computer. [Install Fae](/fae/start/install/) lists both.

## Start it

```sh
fae start
```

The first time, Fae asks how you want to sign in from other computers. If you aren't sure, choose a password:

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

It doesn't ask again. [Choose how to sign in](/fae/use/signing-in/) explains the four ways, and how to change this later.

Fae starts the kind of desktop that you already use. If you use none and there are several, it asks which one you want.

The desktop runs under your own account and needs no administrator rights. It keeps running when you close the
terminal.

## Open it

On another computer with Fae, use the address that `fae start` has printed:

```sh
fae server:32
```

Or open the app and enter `server:32`:

![The start window of the app, with a field for an address or a link.](../../../assets/connect.webp)

On the same computer, `fae connect` is enough.

From a browser, with nothing to install, open `https://server:8032`. The port is 8000 plus the desktop's number. The browser shows
a warning, because Fae makes its own certificate. [Certificates](/fae/servers/certificates/) explains how to replace it.

If you can't connect, the server's firewall may be closed. [Open the port](/fae/use/connecting/#open-the-port).

## Find your way around

- Rest the pointer at the top edge of the window to open the panel. It holds the settings, chat, files and everything
  else.
- Press <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Enter</kbd> for full screen, or <kbd>Ctrl</kbd> <kbd>Command</kbd>
  <kbd>F</kbd> on a Mac.
- Close the window whenever you like. The desktop and its programs stay open.

## See and end your desktops

```sh
fae list
fae stop 32
```

`fae stop` ends the desktop and every program in it.

If you use several, give them names, such as `fae start --name work`. You can then write `work` instead of the number.
