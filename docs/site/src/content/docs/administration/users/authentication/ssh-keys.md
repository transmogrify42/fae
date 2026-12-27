---
title: SSH keys
description: Sign in to your own virtual desktops with the SSH key that you have already.
---

If you already use an SSH key for your server, you can open your virtual desktops with the same key. You don't have to remember another password.

SSH keys work only in the Fae app and only for your own virtual desktops, not in a browser or on a shared server. If you sometimes want to use a browser too, [add a password](/fae/administration/users/authentication/password/) as a second method.

## Setup

Run this on the server:

```sh
fae auth add ssh-key
```

You see the keys that can already sign in to your account with SSH. Choose the one that you want to use.

## Signing in

Connect as usual. Your key is used by itself, also if it is in an SSH agent:

```sh
fae server:work
```

The computer that you connect from needs OpenSSH 8.1 or later.

## Other people

To let someone else sign in with their key, ask them for the public part, which is a file such as `id_ed25519.pub`. Then add them:

```sh
fae user add ben --ssh-key ben.pub
```

Ben can now sign in. To let them into a virtual desktop, [share it with them](/fae/collaboration/sharing/#sharing-with-people-who-sign-in).
