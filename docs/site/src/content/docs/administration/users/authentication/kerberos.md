---
title: Kerberos
description: Let people sign in to a shared server with their ticket from Active Directory or FreeIPA.
---

In a network with Active Directory, FreeIPA or another Kerberos realm, people get a ticket when they sign in to their own computer. Fae can accept that
ticket, so they don't have to type anything. It is for shared servers only.

## Set it up

The server needs a key for the service `HTTP/server.example.com`, with its full name. By default, Fae looks for it in `/etc/krb5.keytab`. Then name
the realm:

```toml title="/etc/fae/kerberos.toml"
realm = "EXAMPLE.COM"

# The rest is optional.
keytab = "/etc/fae/fae.keytab"              # default: /etc/krb5.keytab
passwords = false                           # no passwords next to this

[[accounts]]                                # default: zoe@EXAMPLE.COM uses the Linux account zoe
person = "zoe@EXAMPLE.COM"
account = "ec2-user"
```

## Sign in with a ticket

People have to use the full name of the server:

```sh
fae connect --kerberos fae://server.example.com
```

On Windows, their sign-in to the computer is enough. On Linux and macOS, they may have to run `kinit` first.

Browsers only send a ticket to servers that their settings allow. In Chrome, that is the policy `AuthServerAllowlist`, and in Firefox it is
`network.negotiate-auth.trusted-uris`.
