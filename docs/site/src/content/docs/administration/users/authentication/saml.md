---
title: SAML
description: Let people sign in to a shared server through a provider that uses SAML 2.0.
---

With SAML, people sign in to a shared server with the account that they already have at your organization. It does the same as [OAuth](/fae/administration/users/authentication/oauth/), but is harder to set up. Use SAML only if your provider doesn't support OpenID Connect.

SAML works only on a shared server, not for your own virtual desktops.

## Setup

1. Register Fae as a service at your provider, with the name of your server in place of `server.example.com`:

   | Setting | Value |
   | --- | --- |
   | Entity ID | `https://server.example.com/saml` |
   | Address for answers (ACS URL) | `https://server.example.com/saml` |
   | Signature | SHA-256 or better |
   | Encryption | Off. HTTPS already protects the answers |

2. Download the provider's metadata, and save it as `/etc/fae/saml-metadata.xml`. When the provider changes its certificate, download it again.

3. Write this file:

   ```toml title="/etc/fae/saml.toml"
   # On the button: "Sign in with Example Corp"
   name = "Example Corp"
   # What people open in their browser
   address = "https://server.example.com"
   metadata = "/etc/fae/saml-metadata.xml"

   # The rest is optional.
   # Default: the NameID
   person-attribute = "uid"
   groups-attribute = "groups"
   # If the provider needs another entity ID
   entity = "fae"
   # zoe@example.com uses the Linux account zoe
   domain = "example.com"
   # No passwords next to this
   passwords = false
   ```

## Signing in

People open the address of the server, and choose the button with the name of your provider. They always have to start on the server's page. If your provider has a page with a list of apps, Fae can't be opened from it.
