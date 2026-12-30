---
title: Quick start
description: Start your first virtual desktop, connect to it, and pick up where you left off.
---

Fae gives you a Linux desktop that you can open from any computer and that keeps running when you walk away. Close the window halfway through something, and it will all still be there when you connect again.

To set up your first one, you'll need a Linux computer with Fae and a desktop environment on it. If you don't have those yet, start with [Installation](/fae/start/install/). The examples below call that computer `server` and its user `zoe`, so swap in your own names as you go.

## 1. Start a virtual desktop

Open a terminal on the Linux computer and run:

```sh
fae start
```

The first time you do this, you'll be asked how you want to sign in when you connect. A password is the simplest option, so type `3` and make one up. It's only used for Fae, and it shouldn't be the same as your Linux password.

Once that's done, Fae starts the virtual desktop and prints the command you'll use to connect to it:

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

The `32` at the end is the number of your virtual desktop. Yours may be different. The virtual desktop runs in the background, so you can close the terminal.

## 2. Connect to it

You can connect with the Fae app, or with a browser if you'd rather not install anything.

### With the Fae app

Run the command that `fae start` printed, or open the app and type the address `server:32`:

```sh
fae server:32
```

If your username isn't the same on both computers, include it in the address, as in `zoe@server:32`.

The first time you connect, the app may show you the computer's fingerprint, so that you can make sure you've reached the right one. Run `fae service status` on the Linux computer, and if the two fingerprints match, click **It's the same**. Then enter your password, and your virtual desktop opens.

### With a browser

Go to `https://server:8032`. The port is always 8000 plus the number of the virtual desktop.

Your browser will warn you that it doesn't recognize the certificate. That's expected, because Fae created the certificate itself. On a network you trust, it's fine to continue, and you can [install a certificate](/fae/administration/server/certificates/) later to get rid of the warning. Then sign in with your username and password.

:::tip[Can't connect?]
The most common reason is a firewall on the Linux computer. [Allow port 8032](/fae/troubleshooting/#you-cant-connect) and try again.
:::

## 3. Find your way around

You can now use the virtual desktop just as if you were sitting in front of the Linux computer, with the same programs and files.

Fae's own controls stay hidden until you need them. Move the pointer to the middle of the window's top edge to bring up the toolbar, where you can change settings, transfer files or open a whiteboard. On a Mac, you can also choose **View > Show Panel** in the menu bar:

![The toolbar at the top of the window, with the buttons Settings, Whiteboard and Files.](../../../assets/toolbar.webp)

To fill your whole screen with the virtual desktop, press <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Enter</kbd>, or <kbd>Ctrl</kbd> <kbd>Command</kbd> <kbd>F</kbd> on a Mac. Press the same keys again to go back to a window.

## 4. Come back later

When you want to take a break, just close the window. Your programs keep running, and connecting to the same address brings you right back to them.

When you're finished with the virtual desktop for good, save your work and log out from the desktop's menu. That closes its programs and shuts it down.

## What's next

Now that you have a virtual desktop running, you can:

- [Start several and give them names](/fae/desktops/managing/), so that each project has its own.
- [Upload and download files](/fae/desktops/files/), and copy and paste between the two computers.
- [Invite someone else](/fae/collaboration/sharing/) to watch or work with you.
- [Set up a shared server](/fae/administration/server/setup/) for your whole team.
