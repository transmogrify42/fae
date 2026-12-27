---
title: Quick start
description: Start a virtual desktop, and open it in the Fae app or a browser.
---

Start a virtual desktop on a Linux computer, and open it in the Fae app or a browser.

First [install Fae and a desktop environment](/fae/start/install/) on the Linux computer. In the examples, this computer is called `server` and your username is `zoe`. Use your own names instead.

## 1. Start a virtual desktop

In a terminal on the Linux computer, run:

```sh
fae start
```

The first time, you choose how to sign in. Choose 3 and enter a new password, because this is the easiest method. You can [change it later](/fae/administration/server/setup/#sign-in-methods).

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

The last line is the address of your virtual desktop: the name of the computer, and the number 32.

## 2. Open it

### In the Fae app

Enter `server:32` in the app, or run this in a terminal:

```sh
fae server:32
```

If you have a different username on the Linux computer, put it in front, such as `zoe@server:32`.

The app may show you a fingerprint and ask whether this is the right computer. To check, run `fae service status` on the Linux computer. If you see the same fingerprint there, continue. Then enter the password that you chose.

### In a browser

Open `https://server:8032`. The port is 8000 plus the number of the virtual desktop.

The browser warns you that it doesn't know the certificate of this computer. On your own network, you can continue for now, and [install a certificate](/fae/administration/server/certificates/) later. Then enter your username and the password that you chose.

:::tip[If you can't connect]
A firewall on the Linux computer probably blocks the connection. [Allow port 8032](/fae/troubleshooting/#you-cant-connect).
:::

## 3. Use it

Your programs, files and settings are the ones of the Linux computer. For full screen, press <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Enter</kbd>, or <kbd>Ctrl</kbd> <kbd>Command</kbd> <kbd>F</kbd> on a Mac.

For everything else, move the pointer to the top edge of the window. The toolbar appears:

![The toolbar at the top of the window, with the buttons Settings, Whiteboard and Files.](../../../assets/toolbar.webp)

## 4. Leave it or end it

Close the window to leave. Your programs stay open, and you can continue the next time you connect.

If you don't need the virtual desktop any more, save your work and log out from its menu. This closes all its programs.

## Next steps

- [Name your virtual desktops](/fae/desktops/managing/), and use several at once
- [Upload and download files](/fae/desktops/files/)
- [Share a virtual desktop](/fae/collaboration/sharing/) with someone
- [Set up a server](/fae/administration/server/setup/) for several people
