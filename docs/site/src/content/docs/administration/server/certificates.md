---
title: Certificates
description: Give a server a certificate, so that browsers show no warning.
---

When people open a virtual desktop in a browser, the browser warns them that the connection isn't private. This is because Fae makes its own certificate, which browsers don't know. The connection is encrypted anyway, but people shouldn't get used to ignoring such warnings. With a certificate that browsers
trust, the warning is gone.

If everyone uses the Fae app, you don't need one.

## Getting a certificate

Your organization may have its own authority for certificates. Otherwise, you can get one for free from [Let's Encrypt](https://letsencrypt.org), or with `tailscale cert` if you use Tailscale. The certificate has to be for the name that people type to reach the server, such as `server.example.com`.

You get two files, the certificate and its key.

## Shared servers

Write the paths of both files into `/etc/fae/service.env`, and restart Fae. The account `fae` needs permission to read them:

```sh title="/etc/fae/service.env"
FAE_CERTIFICATE=/etc/fae/server.crt
FAE_KEY=/etc/fae/server.key
```

```sh
sudo systemctl restart fae
```

## Your own virtual desktops

If you use Fae only for yourself, run this once. You don't have to repeat it after a restart:

```sh
fae service start --certificate server.crt --key server.key
```

This is for the page with [all your virtual desktops](/fae/desktops/managing/#listing-virtual-desktops) at `https://server:8443`. If you also open them directly by their number, such as `https://server:8032`, set these variables before you start a virtual desktop, for example in `~/.profile`:

```sh
export FAE_CERTIFICATE=~/server.crt FAE_KEY=~/server.key
fae start
```

## Renewing a certificate

Certificates expire, those from Let's Encrypt after three months. Replace the two files with the new ones, or let the program that renews them do it. The new certificate is used within an hour, and you don't have to restart anything.
