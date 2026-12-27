---
title: Quick start
description: Start your first virtual desktop on a Linux computer, and open it from another one.
---

A virtual desktop is a Linux desktop that runs on a server, and that you use from another computer. You can close your laptop, and everything keeps running until you come back.

To try it, you need a Linux computer with [Fae and a desktop environment](/fae/start/install/), and a second computer to connect from. The Linux computer is called `server` in the examples, and the username is `zoe`. You don't need administrator rights.

## 1. Start a virtual desktop

Open a terminal on the server, or connect to it with SSH, and run:

```sh
fae start
```

The first time, you choose how you want to sign in from other computers. For a first try, choose a password. It is only for Fae, so don't use the one of your account on the server.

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

The number 32 stands for this virtual desktop. You need it to connect. You can close the terminal now.

## 2. Connect

**With the app:** run the command that you got from `fae start`, or open Fae and enter the address `server:32`:

```sh
fae server:32
```

If your username on the server is different from the one on this computer, write `fae zoe@server:32`.

You may see a fingerprint the first time, which shows whether you are really connected to your own server. Run `fae service status` on the server, and continue if both fingerprints are the same.

**With a browser:** open `https://server:8032`. The number at the end is always 8000 plus the number of the virtual desktop. Your browser warns you about the server's certificate, because it was made on the server and not by a company that browsers know. For a first try on your own network, you can continue.
Later, you can [use a certificate that browsers trust](/fae/administration/server/certificates/).

Enter your username and password, and you see your virtual desktop.

:::tip[If you can't connect]
The server's firewall probably blocks the connection. [Allow port 8032](/fae/troubleshooting/#you-cant-connect) for UDP and TCP.
:::

## 3. Look around

Use the virtual desktop like any other computer. Move the pointer to the top edge of the window to open the toolbar:

![The toolbar at the top of the window, with the buttons Settings, Whiteboard and Files.](../../../assets/toolbar.webp)

For full screen, press <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Enter</kbd>, or <kbd>Ctrl</kbd> <kbd>Command</kbd> <kbd>F</kbd> on a Mac.

## 4. Leave and come back

Close the window when you are done. Your programs stay open on the server. When you connect again, from this computer or another one, you can continue where you stopped.

To end the virtual desktop with all its programs, log out from its menu, or run `fae stop 32` on the server.

## Next steps

- [Manage several virtual desktops](/fae/desktops/managing/), and give them names.
- [Copy files](/fae/desktops/files/) between your computer and the virtual desktop.
- [Share a virtual desktop](/fae/collaboration/sharing/) with someone.
- [Set up a server](/fae/administration/server/setup/) for several people.
