---
title: Certificates
description: Give a server a certificate, so that browsers show no warning.
sidebar:
  order: 2
---

Without a certificate of yours, each server makes its own. The app checks it through the link or remembers it. Browsers
show a warning.

Any certificate that your browsers trust works, for example from your organization, Let's Encrypt or `tailscale cert`. It has to be
for the name that people type.

## For a managed server

Write both paths, and make sure that the account `fae` can read the files:

```sh title="/etc/fae/service.env"
FAE_CERTIFICATE=/etc/fae/server.crt
FAE_KEY=/etc/fae/server.key
```

```sh
sudo systemctl restart fae
```

## For your own desktops

Set the same two variables before you start a desktop, for example in `~/.profile`:

```sh
export FAE_CERTIFICATE=~/server.crt FAE_KEY=~/server.key
fae start --name work
```

## Renewal

The files are read again every hour. A renewed certificate needs no restart.
