---
title: Kerberos
description: Let people sign in to a shared server with their ticket from Active Directory or FreeIPA.
---

Let people open their virtual desktops on a shared server without signing in again, once they have signed in to their own computer. You need Active Directory, FreeIPA or
another Kerberos realm. It isn't available for your own virtual desktops.

## Setup

1. Put a key for the service `HTTP/server.example.com`, with the server's full name, into `/etc/krb5.keytab`.
2. Name the realm:

```toml title="/etc/fae/kerberos.toml"
realm = "EXAMPLE.COM"

# The rest is optional.
keytab = "/etc/fae/fae.keytab"              # default: /etc/krb5.keytab
passwords = false                           # no passwords next to this

[[accounts]]                                # default: zoe@EXAMPLE.COM uses the Linux account zoe
person = "zoe@EXAMPLE.COM"
account = "ec2-user"
```

## Signing in

People have to use the full name of the server:

```sh
fae connect --kerberos fae://server.example.com
```

On Windows, their sign-in to the computer is enough. On Linux and macOS, they may have to run `kinit` first.

In a browser, this works only if its settings allow it for your server. In Chrome, that is the policy `AuthServerAllowlist`, and in Firefox it is
`network.negotiate-auth.trusted-uris`.
