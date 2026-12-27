---
title: Username and password
description: Let people sign in with a password.
---

Sign in with a username and a password. This is the simplest way, and works in the app and in every browser. If you aren't sure which way to choose for your own virtual
desktops, take this one.

## Your own virtual desktops

Choose a password that is only for Fae:

```sh
fae auth add password
```

Your username is the one of your account on the computer. The password should be a different one.

If others should sign in too, [add them](/fae/administration/users/managing-users/#new-users). To change a password:

```sh
fae user password        # yours
fae user password andy
```

Computers where the old one was used then have to sign in again.

## Shared servers

On a [shared server](/fae/administration/server/setup/), people use the password of their account there. You don't have to set anything up. It also works for accounts from a
directory such as Active Directory, if people can use those to sign in to the server.

To let only some people sign in, change `/etc/pam.d/fae`.

If everyone has another way to sign in, turn passwords off. Write `passwords = false` in the settings of that way, such as
[`openid.toml`](/fae/administration/users/authentication/oauth/#settings).
