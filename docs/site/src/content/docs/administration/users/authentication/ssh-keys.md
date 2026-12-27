---
title: SSH keys
description: Sign in to your own virtual desktops with an SSH key.
---

If you use an SSH key to sign in to a computer, you can open your virtual desktops there with the same key. You then never type a password, because
the app finds the key by itself. Fae uses it only to recognize you. The connection goes straight to the desktop and not through SSH.

This works for your own virtual desktops, not on a shared server.

## Setup

```sh
fae auth add ssh-key
```

Fae suggests the keys that let you in to this computer over SSH now. The app then finds the key by itself when you connect, also if it is
in an SSH agent. The computer that you connect from needs OpenSSH 8.1 or later.

Browsers can't use SSH keys. If you also want to connect from one, add another way, such as a
[password](/fae/administration/users/authentication/password/).

## Other users

Add them with their public key:

```sh
fae user add ben --ssh-key ben.pub
```

Then [share a virtual desktop](/fae/collaboration/sharing/#users-and-groups) with them.
