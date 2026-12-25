---
title: Require managed computers
description: Let people in only from computers that your organization manages.
sidebar:
  order: 6
---

A server can check whether someone's computer is managed in two ways:

- **A certificate** that your device manager gives to managed computers.
- **A claim** from your sign-in provider.

Set up either or both:

```toml title="/etc/fae/devices.toml"
authorities = "/etc/fae/devices-ca.pem"     # issues certificates only to managed computers
revoked = ["/etc/fae/devices-revoked.pem"]  # optional

claim = "managed"                           # in the provider's ID token, or a SAML attribute
values = ["true"]                           # optional: any of these counts
```

Then require it with a policy:

```cedar title="/etc/fae/policy.cedar"
@id("managed-only")
@message("Use a computer that Example Corp manages.")
forbid (principal, action in [Fae::Action::"start", Fae::Action::"join"], resource)
unless { context.managedDevice };
```

Browsers offer the certificate if the system has it. The app takes a file with the certificate and its key:

```sh
fae connect --device-certificate laptop.pem fae://server
```

On macOS and Windows, `--managed-computer` finds the certificate where device managers put it.

## Limits

- The certificate is checked with every connection. To shut out a computer, revoke its certificate.
- A claim lasts until the person signs in again, for at most 24 hours.
- A connection has one certificate. If people also sign in with a certificate, it has to come from an authority in both files.
- Links from `fae share` and connections over SSH never count as managed.
- The account `fae` has to be able to read the authorities. Run `sudo systemctl restart fae` after you change them.
