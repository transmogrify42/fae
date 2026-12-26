---
title: Certificates
description: Give a server a certificate, so that browsers show no warning.
---

Fae encrypts every connection, and makes a certificate for that by itself. The app remembers it and notices if it changes. Browsers don't know it,
so they warn people. If people connect with a browser, give Fae a certificate that browsers trust.

You can get one from your organization, from Let's Encrypt or with `tailscale cert`. It has to be for the name that people type.

## On a shared server

Write where the files are, and make sure that the account `fae` can read them:

```sh title="/etc/fae/service.env"
FAE_CERTIFICATE=/etc/fae/server.crt
FAE_KEY=/etc/fae/server.key
```

```sh
sudo systemctl restart fae
```

## For your own desktops

Give it to your service, which remembers it:

```sh
fae service start --certificate server.crt --key server.key
```

That covers the address with [all your desktops](/fae/desktops/managing/#choose-from-all-your-desktops). For desktops that you open by their number, set
these variables before you start them, for example in `~/.profile`:

```sh
export FAE_CERTIFICATE=~/server.crt FAE_KEY=~/server.key
fae start
```

## When a certificate is renewed

You don't have to do anything. Fae reads the files again every hour.
