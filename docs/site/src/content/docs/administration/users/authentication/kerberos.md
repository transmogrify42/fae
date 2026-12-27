---
title: Kerberos
description: Let people open their virtual desktops without signing in again.
---

In a network with Active Directory or FreeIPA, people sign in to their own computer. With Kerberos, that is enough for Fae too. They open their virtual desktops on a shared server without typing a password again.

Kerberos works only on a shared server, not for your own virtual desktops. It is best together with another sign-in method, for people who connect from a computer outside of your network.

## Setup

1. Create a key for the service `HTTP/server.example.com`, with the full name of your server, and save it in `/etc/krb5.keytab`. In Active Directory and FreeIPA, this is called a keytab.

2. Write the name of your realm into this file:

   ```toml title="/etc/fae/kerberos.toml"
   realm = "EXAMPLE.COM"

   # The rest is optional.
   # Default: /etc/krb5.keytab
   keytab = "/etc/fae/fae.keytab"
   # No passwords next to this
   passwords = false

   # Default: zoe@EXAMPLE.COM uses the Linux account zoe
   [[accounts]]
   person = "zoe@EXAMPLE.COM"
   account = "ec2-user"
   ```

## Signing in

In the Fae app, people connect with the full name of the server:

```sh
fae connect --kerberos fae://server.example.com
```

On Windows, nothing else is needed. On Linux and macOS, people may have to run `kinit` first.

Browsers use Kerberos only for servers that you allow. In Chrome, set the policy `AuthServerAllowlist`, and in Firefox `network.negotiate-auth.trusted-uris`.
