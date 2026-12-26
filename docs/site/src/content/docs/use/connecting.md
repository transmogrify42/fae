---
title: Connect to a desktop
description: Open a desktop on this computer or on another one, from the app or a browser.
sidebar:
  order: 1
---

## On this computer

```sh
fae connect 32
```

If you have only one desktop, `fae connect` is enough. `fae list` shows them all.

## On another computer

Write the computer and the desktop's number:

```sh
fae server:32
```

In the app, enter `server:32` in the start window. In a browser, open `https://server:8032`, which is 8000 plus the desktop's
number.

Fae asks you to sign in. The next time, it recognizes your computer and connects at once.

If the desktop has a name, that works too. Without either, you choose from a list, where you can also start a new desktop:

```sh
fae server:work
fae connect server
```

### Sign in as someone else

Put the username in front:

```sh
fae zoe@server:32
```

### Sign in with a certificate

```sh
fae connect server:32 --certificate me.pem   # from a file
fae connect server:32 --smart-card           # from a smart card
```

### Check the fingerprint

The first time that you connect to a computer, Fae may show a fingerprint. Compare it with the one that `fae service status`
shows on that computer. If they are the same, nobody is in between. With a password, Fae checks this by itself.

## With a one-time link

A link lets you in from a computer where you can't sign in. Make one on the server:

```sh
fae url 32             # opens in the app
fae url 32 --browser   # opens in a browser
```

Open it within a day. It works once, and tells Fae that you are the one who opened it. That computer can then always come back to
this desktop, but it can't open any other.

Don't give your link to someone else, because Fae would think that they are you. [Invite them](/fae/use/sharing/) instead.

### On your phone

While you are connected, open the settings and choose **Show code** next to **Another device**. Scan the code with your phone.

## Open the port

Your computer has to be able to reach these ports on the server. Allow them in its firewall, for UDP and TCP:

- 8000 plus the desktop's number. Desktop 32 uses port 8032.
- 8443, to choose from a list or to use a name. On a [managed server](/fae/servers/setup/) it is 443, and no other is needed.

## Through SSH

If the server's firewall lets nothing in but SSH, put `ssh://` in front. Fae uses SSH only when you ask for it this way.

```sh
fae ssh://zoe@server:32
```

You sign in as you do with `ssh`. Names from your `~/.ssh/config` work too.

To see the desktop in your browser instead, run this on your own computer and open the address that it prints:

```sh
fae tunnel ssh://zoe@server:32
```

## On a slow connection

Open the settings and choose **Connection**. **Use less data** makes colored text and fine lines a little softer, and **Speed limit**
sets how much Fae may use. Both change only your own picture. From the command line:

```sh
fae connect server:32 --less-data
fae connect server:32 --limit 5     # megabits per second
```
