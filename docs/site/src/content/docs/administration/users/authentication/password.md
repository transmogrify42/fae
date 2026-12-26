---
title: Username and password
description: Let people sign in with a password.
---

A password works everywhere and needs nothing else. It is different for your own desktops and for a shared server.

## For your own desktops

Fae has passwords of its own, which have nothing to do with the accounts on the computer:

```sh
fae auth add password
```

Your username is the one of your account, and Fae asks for a new password. Don't use the one of your account. The app proves that you know it without
sending it.

If others should sign in too, [add them](/fae/administration/users/managing-users/#add-people). Everyone's password, including yours, can be changed
like this:

```sh
fae user password        # yours
fae user password andy
```

Computers where the old one was used then have to sign in again.

## On a shared server

People use the password of their account on the server. This works right after the setup, also for accounts from a directory such as Active Directory, if
people can use those to sign in to the server.

Linux checks the password with the settings in `/etc/pam.d/fae`. Change that file if, for example, only some people should be able to sign in.

If everyone has another way to sign in, turn passwords off. Write `passwords = false` in the settings of that way, such as
[`openid.toml`](/fae/administration/users/authentication/oauth/#more-settings).
