---
title: Start your first desktop
description: Start a desktop, open it, and find it again later.
sidebar:
  order: 2
---

You need Fae and a desktop environment on the same Linux computer. [Install Fae](/fae/start/install/) lists both.

## Start it

```sh
fae start --name work
```

The desktop runs under your own account and needs no administrator rights. It keeps running when you close the
terminal.

## Open it

On the same computer:

```sh
fae connect work
```

From another computer that can reach the first one over SSH:

```sh
fae connect zoe@server:work
```

Or open the app without a command, and enter `server:32` or a link:

![The start window of the app, with a field for an address or a link.](../../../assets/connect.webp)

From a browser, with nothing to install, open the link that this command prints:

```sh
fae url work --browser
```

The browser shows a warning, because the desktop's certificate is self-signed. [Certificates](/fae/servers/certificates/)
explains how to replace it.

## Find your way around

- Rest the pointer at the top edge of the window to open the panel. It holds the settings, chat, files and everything
  else.
- Press <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Enter</kbd> for full screen, or <kbd>Ctrl</kbd> <kbd>Command</kbd>
  <kbd>F</kbd> on a Mac.
- Close the window whenever you like. The desktop and its programs stay open.

## See and end your desktops

```sh
fae list
fae stop work
```

`fae stop` ends the desktop and every program in it.
