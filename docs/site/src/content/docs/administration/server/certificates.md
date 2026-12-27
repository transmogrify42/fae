---
title: Certificates
description: Give a server a certificate, so that browsers show no warning.
---

Give Fae a certificate that browsers trust, so that they don't warn people when they connect. You need this only if people use a browser. The Fae app works without it, and
connections are encrypted either way.

You can get a certificate from your organization, from Let's Encrypt or with `tailscale cert`. It has to be for the name that people type to reach the server. When you renew it,
replace the files, and the new ones are in use within an hour.

## Shared servers

Write where the certificate and its key are, and restart Fae. The account `fae` has to be able to read both files:

```sh title="/etc/fae/service.env"
FAE_CERTIFICATE=/etc/fae/server.crt
FAE_KEY=/etc/fae/server.key
```

```sh
sudo systemctl restart fae
```

## Your own virtual desktops

Run this once. It also applies after a restart:

```sh
fae service start --certificate server.crt --key server.key
```

This is for the address with [all your virtual desktops](/fae/desktops/managing/#listing-virtual-desktops). If you also open them by their number, set these variables
before you start them, for example in `~/.profile`:

```sh
export FAE_CERTIFICATE=~/server.crt FAE_KEY=~/server.key
fae start
```
