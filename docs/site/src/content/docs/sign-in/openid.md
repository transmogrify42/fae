---
title: OAuth
description: Sign in with Keycloak, Okta, Entra ID, Google or another provider.
sidebar:
  order: 2
---

These steps are for a [managed server](/fae/servers/setup/). For your own desktops, run [`fae auth add oauth`](/fae/use/signing-in/#oauth).
The provider has to support OpenID Connect.

Administrators can also do this under **Authentication** in [the console](/fae/servers/console/), or with `sudo fae auth add oauth`.
The file has more settings.

1. Register a client at your provider with the redirect address `https://server/`. Use the address that people open. The app
   uses it too.

2. Save the client's secret in a file that only root can read:

   ```sh
   sudo install -m 600 /dev/null /etc/fae/openid.secret
   sudoedit /etc/fae/openid.secret
   ```

3. Write the settings:

   ```toml title="/etc/fae/openid.toml"
   name = "Example Corp"                       # on the button: "Sign in with Example Corp"
   issuer = "https://id.example.com/realms/example"
   client = "fae"
   secret-file = "/etc/fae/openid.secret"

   # The rest is optional.
   passwords = false                           # no passwords next to this
   scopes = ["profile", "email"]
   person-claim = "preferred_username"         # says who someone is
   groups-claim = "groups"                     # says which groups they are in
   domain = "example.com"                      # zoe@example.com uses the account zoe
   ```

:::caution
Choose a claim for `person-claim` that people can't change themselves at the provider.
:::

People who use the app sign in in their browser. The browser shows a number, which has to match the one in the app. Tell people
to stop if they didn't start the app themselves.
