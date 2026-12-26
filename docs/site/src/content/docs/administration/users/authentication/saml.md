---
title: SAML
description: Let people sign in to a shared server with a provider that uses SAML 2.0.
---

SAML does the same as [OAuth](/fae/administration/users/authentication/oauth/): people sign in with an account that they already have at your
organization's provider. Use it if your provider doesn't support OpenID Connect. It is for shared servers only.

## Set it up

1. Register a service at your provider:

   | Setting | Value |
   | --- | --- |
   | Entity ID | `https://server.example.com/saml` |
   | Address for answers (ACS URL) | `https://server.example.com/saml` |
   | Signature | SHA-256 or better |
   | Encryption | Off. HTTPS already protects the answers |

2. Save the provider's metadata as `/etc/fae/saml-metadata.xml`. Get it again whenever the provider changes its certificate.

3. Write the settings:

   ```toml title="/etc/fae/saml.toml"
   name = "Example Corp"                       # on the button: "Sign in with Example Corp"
   address = "https://server.example.com"      # what people open in their browser
   metadata = "/etc/fae/saml-metadata.xml"

   # The rest is optional.
   person-attribute = "uid"                    # default: the NameID
   groups-attribute = "groups"
   entity = "fae"                              # if the provider needs another entity ID
   domain = "example.com"                      # zoe@example.com uses the Linux account zoe
   passwords = false                           # no passwords next to this
   ```

People have to start at the server's own page. It doesn't work from the provider's list of apps.
