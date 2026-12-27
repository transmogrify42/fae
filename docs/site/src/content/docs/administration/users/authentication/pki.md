---
title: PKI
description: Let people sign in with personal certificates and smart cards.
---

Let people sign in with a personal certificate instead of a password. The certificate is a file on their computer, or on a smart card such as an employee badge.
This is for you if your organization already issues certificates to people.

Everyone who has a valid certificate can sign in, so you don't have to add people one by one.

## Setup

You need the certificate of the authority as a file. Run this on the server:

```sh
fae auth add pki        # for your own desktops
sudo fae auth add pki   # on a shared server
```

For your own virtual desktops, also enter the name in your certificate, its DN. This prints it:

```sh
openssl x509 -in me.pem -noout -subject
```

On a shared server, restart the service afterwards with `sudo systemctl restart fae`, so that browsers offer the right certificates. You can also
set this up in the [admin console](/fae/administration/server/admin-console/), under **Authentication**.

## Certificates and smart cards

In the app, name the file with your certificate, or use your smart card. In a browser, choose your certificate from the list that opens:

```sh
fae connect server:32 --certificate zoe.pem
fae connect server:32 --smart-card
```

For smart cards, the computer in front of you needs [OpenSC](https://github.com/OpenSC/OpenSC). If your card has a library of its own, name it, such as
`--smart-card=/usr/lib/library.so`.

On macOS and Windows, `--my-certificate` uses the certificates in the keychain or in the Windows certificate store.

## Settings

Use this file to turn off passwords, or to lock out people whose certificates were revoked. For your own virtual desktops, it is `~/.config/fae/certificates.toml`.

```toml title="/etc/fae/certificates.toml"
authorities = "/etc/fae/people-ca.pem"      # who issues certificates to people

# The rest is optional.
revoked = ["/etc/fae/revoked.pem"]          # lists of revoked certificates
person = "common-name"                      # or "email", or "principal-name" from Active Directory
domain = "example.com"                      # zoe@example.com uses the Linux account zoe
passwords = false                           # no passwords next to this
```

- The account `fae` has to be able to read the authorities. Restart the service after you change them.
- New lists of revoked certificates apply right away. Keep them current: once a list has expired, nobody can sign in with a certificate.
- The organizational units in a certificate are the person's groups. You can use them in [policies](/fae/administration/security/policies/) and to
  [let people in](/fae/administration/users/groups/).
