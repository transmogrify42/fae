---
title: OAuth
description: Let people sign in with their accounts at Keycloak, Okta, Entra ID, Google or another provider.
---

With OAuth, people sign in to Fae with an account that they already have, for example at Google, or at your organization's Keycloak, Okta or Entra ID. They don't need another password, and you don't have to add each person. If someone leaves the organization and their account is closed, they can't sign in to Fae any more either.

You can use OAuth for your own virtual desktops and for a shared server. It works with every provider that supports OpenID Connect.

## Setup

You need permission to register an application at your provider. Providers call this a client, an app registration or an OAuth app.

1. Start the setup on the server:

   ```sh
   fae auth add oauth        # for your own virtual desktops
   sudo fae auth add oauth   # on a shared server
   ```

2. You get an address, such as `https://server/`. Register an application at your provider, and enter this address as its redirect URI.

3. The provider shows you a client ID, and usually a client secret. Enter both in the terminal, together with the provider's own address.

4. For your own virtual desktops, also enter your username at the provider, so that you are the owner.

To check the settings, run `fae auth test oauth`, with `sudo` in front on a shared server. You can also do the setup under **Authentication** in the [admin console](/fae/administration/server/admin-console/).

## Signing in

In a browser, people choose the button with the name of your provider, and sign in on the provider's page.

In the Fae app, the provider's page opens in the browser and shows a number. The app shows a number too, and both have to be the same. Tell people to stop if they get such a page without having opened the app. Someone else may be trying to use their account.

Everyone with an account at the provider can now sign in, but they can't open your virtual desktops until you [share them](/fae/collaboration/sharing/#sharing-with-people-who-sign-in).

## Settings

The setup writes this file. For your own virtual desktops, it is `~/.config/fae/openid.toml`. You can change it, for example to turn off passwords:

```toml title="/etc/fae/openid.toml"
# On the button: "Sign in with Example Corp"
name = "Example Corp"
issuer = "https://id.example.com/realms/example"
client = "fae"
# Only root should be able to read it
secret-file = "/etc/fae/openid.secret"

# The rest is optional.
# No passwords next to this
passwords = false
scopes = ["profile", "email"]
# Says who someone is
person-claim = "preferred_username"
# Says which groups they are in
groups-claim = "groups"
# zoe@example.com uses the Linux account zoe
domain = "example.com"
```

:::caution
`person-claim` is the piece of information that says who someone is. Choose one that people can't change themselves at the provider, because someone could otherwise sign in as another person.
:::
