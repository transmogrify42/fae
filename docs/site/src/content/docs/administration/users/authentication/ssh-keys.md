---
title: SSH keys
description: Sign in to your own virtual desktops with an SSH key.
---

Open your virtual desktops with the SSH key that you already use for that computer, and never type a password.

This works for your own virtual desktops, not on a shared server.

Run this on the computer that has your virtual desktops:

```sh
fae auth add ssh-key
```

Choose one of the keys that you already use there. When you connect, you don't have to name the key, also if it is in an SSH agent. The computer that you connect from needs OpenSSH 8.1 or later.

SSH keys don't work in browsers. If you also want to connect from one, add another way, such as a
[password](/fae/administration/users/authentication/password/).

To let someone else sign in with their key, add it:

```sh
fae user add ben --ssh-key ben.pub
```

Then [share a virtual desktop](/fae/collaboration/sharing/#sharing-with-people-who-sign-in) with them.
