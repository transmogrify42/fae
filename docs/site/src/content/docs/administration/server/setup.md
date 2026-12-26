---
title: Shared server setup
description: Give everyone with an account on a Linux server their own desktops.
---

When someone runs `fae start`, Fae works for them alone. If many people use the same Linux server, you can run Fae once for all of them. They
sign in at one address, and each of them gets desktops under their own account. You decide how they sign in and what they may do.

You need to be an administrator of the server for this.

## Set it up

1. [Install Fae](/fae/start/install/) and a desktop environment on the server.

2. Start the service, which then also starts with the computer:

   ```sh
   sudo fae service setup
   ```

3. Allow port 443 in the firewall, for TCP and UDP.

That's all it takes. Everyone with an account on the server can now open `https://server` and sign in with its password:

![The sign-in page, with fields for the username and the password.](../../../../assets/sign-in.webp)

In the app, they enter the name of the server, or use a terminal:

```sh
fae connect zoe@server        # Zoe's desktop. Starts one if there is none
fae connect zoe@server:work   # one of several
```

People can still run `fae start` in a terminal on the server. Those desktops appear in the same list.

## Choose how people sign in

Without changes, people use the password of their account on the server. You can add other ways, and use several at the same time:

| Way | Choose it if |
| --- | --- |
| [OAuth](/fae/administration/users/authentication/oauth/) | Your people have accounts at a provider such as Keycloak, Okta, Entra ID or Google |
| [PKI](/fae/administration/users/authentication/pki/) | They have certificates or smart cards |
| [Username and password](/fae/administration/users/authentication/password/) | They have accounts on the server, or in a directory that it uses |
| [SAML](/fae/administration/users/authentication/saml/) | Your provider doesn't support OpenID Connect |
| [Kerberos](/fae/administration/users/authentication/kerberos/) | You have Active Directory or FreeIPA, and nobody should have to type anything |

Everyone also needs a Linux account on the server. [Managing users](/fae/administration/users/managing-users/#linux-accounts) shows how Fae can
create those.

## What to do next

- [Give the server a certificate](/fae/administration/server/certificates/), so that browsers show no warning.
- [Make yourself an administrator](/fae/administration/server/admin-console/) in the admin console.
- [Write policies](/fae/administration/security/policies/), if people shouldn't be able to do everything that Fae allows by default.

## Change the sign-in page

If people have to read something before they sign in, such as a legal notice, put it into `/etc/fae/banner.md`. It can use Markdown.

You can also choose the picture behind the page. There are `foxglove`, `sunrise`, `coast`, `mist`, `lake`, `sunset`, `shore` and
`mountain`:

```toml title="/etc/fae/page.toml"
theme = "lake"
```

## Remove it

```sh
sudo fae service remove
```

Open desktops keep running. The settings in `/etc/fae` and the logs stay.
