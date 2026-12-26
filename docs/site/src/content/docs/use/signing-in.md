---
title: Choose how to sign in
description: Set up OAuth, PKI, passwords or SSH keys for your own desktops.
sidebar:
  order: 1.2
---

Fae asks how you want to sign in when you first run `fae start`. You can add more ways later, and use several at the same time.

| Way | What you need | Who can sign in |
| --- | --- | --- |
| OAuth | A provider, such as Keycloak, Okta, Entra ID or Google | Everyone with an account there |
| PKI | The certificate of the authority that issued yours | Everyone with a certificate from it |
| Username and password | Nothing else | People whom you add |
| SSH key | A key | People whom you add |

Signing in only says who someone is. Nobody but you can open your desktops until you [let them in](/fae/use/people/).

```sh
fae auth list
fae auth add            # asks which one
fae auth test           # checks that they work
fae auth remove pki
```

Fae doesn't let you remove the last way that you can sign in with yourself.

On a [managed server](/fae/servers/setup/), an administrator has set this up already, and `fae start` asks nothing.

## OAuth

```sh
fae auth add oauth
```

1. Fae shows an address, such as `https://server:8443/`. Add Fae as a client at your provider, and allow this address for sending
   people back.
2. Enter the address of the provider, the client ID, and the client secret if there is one.
3. Enter your own username there, so that Fae knows which one is you.

Fae asks the provider about itself before it saves anything. The provider has to support OpenID Connect.

Browsers and the app both open the provider's page. [Your service](/fae/use/service/) has to be running for this, and `fae start`
starts it.

## PKI

```sh
fae auth add pki
```

Enter the file with the certificate of the authority, and the DN of your own certificate. This shows it:

```sh
openssl x509 -in me.pem -noout -subject
```

Then connect with `--certificate` or `--smart-card`. Browsers ask which certificate you want to use.

## Username and password

```sh
fae auth add password
```

Your username is that of your account on the computer. The password is only for Fae, so don't use the one of your account. The app
never sends it over the network.

Change it later with `fae user password`. Computers where you used the old one then have to sign in again.

## SSH key

```sh
fae auth add ssh-key
```

Fae suggests the keys that you already use to sign in to this computer. The app then signs in with the same key, and nothing goes
through SSH. Keys in an agent work too. The computer that you connect from needs OpenSSH 8.1 or later, and browsers can't use
SSH keys.

## How long you stay signed in

A computer is recognized for 30 days after it last connected with a password or an SSH key, and for 24 hours after signing in with
OAuth or PKI. A browser forgets you when you close the tab.

```sh
fae user sign-out zoe   # on all computers
```
