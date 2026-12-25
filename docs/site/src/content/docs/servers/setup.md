---
title: Set up a server
description: Let everyone with an account on a computer open desktops over the network.
sidebar:
  order: 1
---

The managed service gives everyone with an account on a Linux server their own desktops. People sign in with the app or a
browser.

## Install

1. [Install Fae](/fae/start/install/) and a desktop environment on the server.

2. Set up the service:

   ```sh
   sudo fae service setup
   ```

3. Allow port 443 in the firewall, for TCP and UDP.

People can now open `https://server` and sign in:

![The sign-in page, with fields for the username and the password.](../../../assets/sign-in.webp)

Or they use the app:

```sh
# Zoe's desktop. Starts one if there is none
fae connect fae://zoe@server

# One of several
fae connect fae://zoe@server/work
```

## Next steps

- [Add a certificate](/fae/servers/certificates/), so that browsers show no warning.
- [Choose how people sign in](/fae/sign-in/overview/). Without changes, they use the password of their account on the server.
- [Write policies](/fae/servers/policies/) to say who may do what.
- [Connect several servers](/fae/many-servers/several-servers/) under one address.

## The sign-in page

`/etc/fae/banner.md` holds a text that people read before they sign in, such as a legal notice. It can contain Markdown.

`/etc/fae/page.toml` sets the page's look:

```toml title="/etc/fae/page.toml"
theme = "lake"
```

The themes are `foxglove`, `sunrise`, `coast`, `mist`, `lake`, `sunset`, `shore` and `mountain`.

## Who can sign in

Passwords are checked by PAM, with the settings in `/etc/pam.d/fae`. To let only some people in, change that file or
[write a policy](/fae/servers/policies/).

## Remove the service

```sh
sudo fae service remove
```

Open desktops keep running. The settings in `/etc/fae` and the logs stay.
