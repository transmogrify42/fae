---
title: Choose how people sign in
description: Compare OAuth, PKI, passwords, SAML and Kerberos on a managed server.
sidebar:
  order: 1
---

This is about [managed servers](/fae/servers/setup/). For your own desktops, see [how to sign in to
those](/fae/use/signing-in/).

| Way | Settings | Good for |
| --- | --- | --- |
| [OAuth](/fae/sign-in/openid/) | `/etc/fae/openid.toml` | Keycloak, Okta, Entra ID, Google and others |
| [PKI](/fae/sign-in/personal-certificates/) | `/etc/fae/certificates.toml` | Smart cards and personal certificates |
| Password of the account | `/etc/pam.d/fae` | One server, or accounts from a directory |
| [SAML](/fae/sign-in/saml/) | `/etc/fae/saml.toml` | Providers without OpenID Connect |
| [Kerberos](/fae/sign-in/kerberos/) | `/etc/fae/kerberos.toml` | Active Directory and FreeIPA, without typing anything |

You can use several at the same time. Write `passwords = false` in a provider's file to turn passwords off. Changes apply
right away.

## Accounts

Everyone needs an account on the server, and gets the one with their name. System accounts, which have a user ID below
1000, are never used.

### Create accounts automatically

Write this on the servers:

```toml title="/etc/fae/accounts.toml"
create = true
```

People then get an account without a password when they first sign in through a provider or a gateway. The user ID is
calculated from their name, so it is the same on every server.

### Share accounts

Rules in the provider's file say who uses which account. The first rule that fits counts, and nobody else can sign in:

```toml
[[accounts]]
person = "zoe"
account = "admin"

[[accounts]]
group = "engineers"
account = "ec2-user"
```

People who share an account have separate desktops, and the audit log has their own names. They share the account's files
and can reach each other's programs.

## Remove someone

To keep someone out right away, block them. This also ends their connections:

```sh
sudo fae block zoe
```

Someone who was removed at the provider can come back for up to 24 hours after signing in. To stop that now:

```sh
sudo fae service sign-out zoe
```

Someone with a password has to sign in again after 24 hours without use, after 7 days in any case, and as soon as the
password changes or is locked. For accounts from a directory such as Active Directory, use `sign-out` too.

Neither ends their desktops or open connections. This ends everything that runs in the account:

```sh
sudo loginctl terminate-user zoe
```
