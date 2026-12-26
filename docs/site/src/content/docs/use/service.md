---
title: One address for all your desktops
description: Your own service lets you choose from your desktops, and start new ones from a browser.
sidebar:
  order: 1.5
---

`fae start` also starts a small service of your own. It needs no administrator rights. At its address you can choose from your
desktops, open one by name, or start a new one:

```sh
fae connect server
fae server:work
```

In a browser, open `https://server:8443`.

Desktops can be reached by number without it.

## See, stop and start it

```sh
fae service status
fae service stop
fae service start
```

Your desktops keep running when you stop it. After you update Fae, stop it and start it again.

## Port

It uses port 8443. If someone else on the same computer uses that already, choose another one, which Fae remembers:

```sh
fae service start --port 9443
```

The app needs that port too: `fae connect fae://server:9443/work`.

## A certificate for browsers

Browsers warn you, because Fae makes its own certificate. If you have one that they trust, Fae remembers it from then on:

```sh
fae service start --certificate server.pem --key server-key.pem
```

## Start it with the computer

If your account may use `cron`, run `crontab -e` and add this line, with the full path to `fae`:

```text
@reboot $HOME/.local/bin/fae service start
```

Some computers end all your programs when you sign out. Then ask an administrator to run `loginctl enable-linger zoe`.

## For many people

An administrator can run one service for everyone on a computer. Each person then has their own account and desktops. [Set up a
managed server](/fae/servers/setup/) explains it.
