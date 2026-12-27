---
title: Certificates
description: Give a server a certificate, so that browsers show no warning.
---

A certificate proves to a browser that it has reached the right server. Fae makes one by itself, so every connection is encrypted from the start. But browsers don't
know who made it, and warn people before they continue. To get rid of the warning, give Fae a certificate that browsers trust. The Fae app
doesn't need this. It remembers the server's certificate, and notices if it changes.

You can get a certificate from your organization, from Let's Encrypt or with `tailscale cert`. It has to be for the name that people type to reach the
server.

## Shared servers

Tell the service where the certificate and its key are, and make sure that the account `fae` can read them:

```sh title="/etc/fae/service.env"
FAE_CERTIFICATE=/etc/fae/server.crt
FAE_KEY=/etc/fae/server.key
```

```sh
sudo systemctl restart fae
```

## Your own virtual desktops

Give the certificate to your [Fae service](/fae/desktops/managing/#the-fae-service), which remembers it:

```sh
fae service start --certificate server.crt --key server.key
```

That covers the address with [all your virtual desktops](/fae/desktops/managing/#listing-your-virtual-desktops). For virtual desktops that you open by their number, set
these variables before you start them, for example in `~/.profile`:

```sh
export FAE_CERTIFICATE=~/server.crt FAE_KEY=~/server.key
fae start
```

## Certificate renewal

You don't have to do anything. Fae reads the files again every hour.
