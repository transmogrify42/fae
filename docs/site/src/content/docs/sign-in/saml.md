---
title: SAML
description: Sign in with a provider that speaks SAML 2.0.
sidebar:
  order: 3
---

Use this if your provider doesn't support [OpenID Connect, which is what Fae calls OAuth](/fae/sign-in/openid/).

1. Register a service at your provider:

   | Setting | Value |
   | --- | --- |
   | Entity ID | `https://server.example.com/saml` |
   | Address for answers (ACS URL) | `https://server.example.com/saml` |
   | Signature | SHA-256 or better |
   | Encryption | Off. HTTPS already protects the answers |

2. Save the provider's metadata as `/etc/fae/saml-metadata.xml`.

3. Write the settings:

   ```toml title="/etc/fae/saml.toml"
   name = "Example Corp"                       # on the button: "Sign in with Example Corp"
   address = "https://server.example.com"      # what people open in their browser
   metadata = "/etc/fae/saml-metadata.xml"

   # The rest is optional.
   person-attribute = "uid"                    # default: the NameID
   groups-attribute = "groups"
   entity = "fae"                              # if the provider needs another entity ID
   domain = "example.com"
   passwords = false
   ```

Get the metadata again when the provider changes its certificate.

People start at the server's own page. Starting from the provider's list of apps doesn't work.
