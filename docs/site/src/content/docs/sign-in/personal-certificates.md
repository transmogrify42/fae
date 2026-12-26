---
title: PKI
description: Sign in with personal certificates and smart cards.
sidebar:
  order: 4
---

These steps are for a [managed server](/fae/servers/setup/). For your own desktops, run [`fae auth add pki`](/fae/use/signing-in/#pki).

```toml title="/etc/fae/certificates.toml"
authorities = "/etc/fae/people-ca.pem"      # who issues certificates to people
revoked = ["/etc/fae/revoked.pem"]          # lists of revoked certificates

# The rest is optional.
person = "common-name"                      # or "email", or "principal-name" from Active Directory
domain = "example.com"
passwords = false
```

- The account `fae` has to be able to read the authorities. Run `sudo systemctl restart fae` after you change them.
- New lists of revoked certificates apply right away. Keep them current: once a list has expired, nobody can sign in with a
  certificate.
- The organizational units in a certificate are the person's groups in policies.

## Sign in

Browsers offer the certificates that they or the system know, including those on smart cards.

The app takes a file or a smart card:

```sh
fae connect --certificate zoe.pem server
fae connect --smart-card server
```

Smart cards need [OpenSC](https://github.com/OpenSC/OpenSC), or the PKCS #11 library from the card's maker:
`--smart-card=/usr/lib/library.so`.

On macOS and Windows, `--my-certificate` uses the certificates in the keychain or in the Windows certificate store.
