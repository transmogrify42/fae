---
title: One address for all your desktops
description: Run your own daemon without administrator rights, and sign in to all your desktops at one address.
sidebar:
  order: 1.5
---

Run a daemon on the server to reach all your desktops there at one address. Sign in from the app or a browser, then open
a desktop or start one. The daemon runs under your own account and doesn't need administrator rights. It is only for
you. To give other people desktops too, [set up a managed server](/fae/servers/setup/).

## Start it

On the server, which has to run Linux:

```sh
fae daemon start
```

The first time, choose a password. It is only for the daemon, so don't use the one of your account. The command prints
the daemon's address and its fingerprint. `fae daemon status` shows them again.

## Sign in

From another computer:

```sh
fae connect fae://zoe@server:8443        # your only desktop, or a list
fae connect fae://zoe@server:8443/work   # the desktop with this name
```

The first time, the app shows a fingerprint. Check that it is the one that the daemon has printed.

In a browser, open `https://server:8443`. The browser warns you, because the daemon makes its own certificate. If you
have a certificate that browsers trust, start the daemon with it:

```sh
fae daemon start --certificate server.pem --key server-key.pem
```

If you have no desktop, signing in starts one. If you have one, it opens. If you have several, choose one or start
another. To start a second one, run `fae start` on the server.

You stay signed in for a day after you last connected. A browser forgets you when you close the tab.

## Port

The daemon uses port 8443. Allow it in the server's firewall for UDP and TCP. If someone else on the same server uses it
already, choose another one:

```sh
fae daemon start --port 9443
```

If the server's firewall is closed, [connect over SSH](/fae/use/connecting/#over-ssh). That needs no daemon.

## Change the password

```sh
fae daemon password
```

Everyone who is signed in has to use the new password. A desktop that is open stays open until it disconnects.

## Start it with the server

If your account may use `cron`, run `crontab -e` and add this line. Use the options that you usually start the daemon
with, and the full path to `fae`:

```text
@reboot $HOME/.local/bin/fae daemon start
```

Some servers end all your programs when you sign out. Then ask an administrator to run `loginctl enable-linger zoe`.

## Update or stop it

After you update Fae, restart the daemon. Desktops keep running, and open ones reconnect:

```sh
fae daemon stop
fae daemon start
```
