---
title: Connect to a desktop
description: Connect over SSH, with a link, with a password or in a browser.
sidebar:
  order: 1
---

| You have | Use |
| --- | --- |
| SSH access to the server | `fae connect zoe@server:work` |
| A link | `fae connect LINK`, or open it in a browser |
| A desktop's password | `fae connect fae://server:8032` |
| [Your own daemon](/fae/use/daemon/) on the server | `fae connect fae://zoe@server:8443`, or `https://server:8443` in a browser |
| An account on a [managed server](/fae/servers/setup/) | `fae connect fae://zoe@server`, or `https://server` in a browser |

`fae` without a command opens a window with the desktops that you opened lately. You can type an address there too.

## Over SSH

Put whatever you would give to `ssh` in front of the desktop's name or number:

```sh
fae connect zoe@server:work
fae server:32        # the same, shorter
fae zoe@10.0.0.7     # your only desktop there
```

Fae has to be installed on both computers. The connection starts over SSH. If the desktop's own port can be reached, the
connection moves there, because it copes better with poor networks.

To use a browser over SSH, run this on your own computer. The server needs no open port, and the browser shows no
warning:

```sh
fae tunnel server:32
```

## With a link

On the server, print a link for yourself:

```sh
fae url work             # for the app
fae url work --browser   # for a browser
```

Open it within a day. The computer that opens it first can come back for as long as the desktop runs. The link doesn't
work on any other computer.

If you click a link in another program, such as an email, the app asks before it connects. A desktop gets what you type and copy,
so connect only to people you trust.

To go on with your phone or another computer, open the settings and choose **Show code** next to **Another device**.
Scan the code there.

## With a password

A password works as often as you like, for anyone who has it:

```sh
fae password work            # people can watch
fae password work --control  # people can also use the mouse and keyboard
```

Then connect with `fae connect fae://server:8032`, or open `https://server:8032`.

## Ports

Links and passwords use port 8000 plus the display number, such as 8032 for `:32`. Allow it in the server's firewall for
UDP and TCP. TCP is the fallback for networks that block UDP. `fae start --port` sets another port, and `--local` opens
none.

## Slow connections

```sh
fae connect work --less-data   # less color detail
fae connect work --limit 5     # at most 5 megabits per second
```

Both are also in the settings, under **Connection**. They change only your own picture.
