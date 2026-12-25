---
title: Kerberos
description: Sign in with a ticket from Active Directory, FreeIPA or another realm.
sidebar:
  order: 5
---

```toml title="/etc/fae/kerberos.toml"
realm = "EXAMPLE.COM"

# The rest is optional.
keytab = "/etc/fae/fae.keytab"              # default: /etc/krb5.keytab
passwords = false

[[accounts]]                                # default: zoe@EXAMPLE.COM uses the account zoe
person = "zoe@EXAMPLE.COM"
account = "ec2-user"
```

The server needs a key for the service `HTTP/server.example.com`, with its full name. People have to use that name in the
address:

```sh
fae connect --kerberos fae://server.example.com
```

On Linux and macOS, run `kinit` first. On Windows, sign in to the computer with your organization's account.

## Browsers

Browsers send tickets only to servers that their settings allow:

- Chrome: the policy `AuthServerAllowlist`
- Firefox: `network.negotiate-auth.trusted-uris`
