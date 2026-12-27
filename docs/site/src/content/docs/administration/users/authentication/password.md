---
title: Username and password
description: Let people sign in with a password.
---

A username and password is the simplest way to sign in. It works in the app and in every browser, and needs nothing but Fae. If you aren't sure which way to
choose for your own virtual desktops, take this one.

Where the password comes from depends on what you run. For your own virtual desktops, you choose one that is only for Fae. On a
[shared server](/fae/administration/server/setup/), people use the password of their account there.

## Your own virtual desktops

Fae has passwords of its own, which have nothing to do with the accounts on the computer:

```sh
fae auth add password
```

Your username is the one of your account, and Fae asks for a new password. Don't use the one of your account. The app proves that you know it without
sending it.

If others should sign in too, [add them](/fae/administration/users/managing-users/#new-users). Everyone's password, including yours, can be changed
like this:

```sh
fae user password        # yours
fae user password andy
```

Computers where the old one was used then have to sign in again.

## Shared servers

People use the password of their account on the server. This works right after the setup, also for accounts from a directory such as Active Directory, if
people can use those to sign in to the server.

Linux checks the password with the settings in `/etc/pam.d/fae`. Change that file if, for example, only some people should be able to sign in.

If everyone has another way to sign in, turn passwords off. Write `passwords = false` in the settings of that way, such as
[`openid.toml`](/fae/administration/users/authentication/oauth/#settings).
