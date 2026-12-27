---
title: Username and password
description: Let people sign in with a username and a password.
---

A password is the easiest method to set up. It works in the Fae app and in every browser, and you don't need a provider or certificates. If you aren't sure which method to use for your own virtual desktops, choose this one.

## Your own virtual desktops

You choose a password when you run `fae start` for the first time. If you chose another method then, you can add a password later:

```sh
fae auth add password
```

Your username is the one of your account on the server. The password is only for Fae, so choose a different one than for your account.

If other people should sign in with a password too, [add them as users](/fae/administration/users/managing-users/#adding-users).

To change a password:

```sh
fae user password        # your own
fae user password andy   # someone else's
```

After that, everyone who used the old password has to sign in again.

## Shared servers

On a [shared server](/fae/administration/server/setup/), you don't have to set anything up. People sign in with the username and password of their Linux account on the server. Accounts from a directory such as Active Directory work too, if people can use them to sign in to the server itself.

If only some of the people with an account should be able to use Fae, change the rules in `/etc/pam.d/fae`.

## Turning passwords off

If everyone has another method, such as OAuth, you can turn passwords off. Nobody can then guess one. Write `passwords = false` into the settings file of the other method, such as [`openid.toml`](/fae/administration/users/authentication/oauth/#settings).
