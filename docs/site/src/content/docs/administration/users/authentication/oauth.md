---
title: OAuth
description: Let people sign in with the accounts of a provider such as Keycloak, Okta, Entra ID or Google.
---

OAuth lets people sign in to Fae with an account that they already have somewhere else, such as at Google or at your organization's Keycloak, Okta or
Entra ID. Nobody needs another password, and you don't have to add people to Fae one by one. The provider says who someone is, and you decide what they
may do.

This page shows how to connect Fae to a provider, for your own virtual desktops or for a shared server. It works with every provider that supports OpenID Connect.

## Setup

Have the settings of your provider open, and run this on the server:

```sh
fae auth add oauth        # for your own desktops
sudo fae auth add oauth   # on a shared server
```

1. Fae shows an address, such as `https://server/`. Make a client for Fae at the provider, and enter this address there as the redirect
   URI.
2. Give Fae the address of the provider, the client ID, and the client secret if there is one.
3. For your own virtual desktops, enter your username at the provider, so that Fae knows which account is you.

Fae asks the provider about itself before it saves anything. `fae auth test oauth` checks it again later. On a shared server, you can also do all of this in the [admin
console](/fae/administration/server/admin-console/), under **Authentication**.

The next time that people connect, Fae sends them to the provider's page. In the app, that page opens in the browser and shows a number, which has to match
the one in the app. Tell people to stop if they see it without having started the app.

Nobody can open your virtual desktops just because they can sign in. [Sharing](/fae/collaboration/sharing/#users-and-groups) shows how to let
them in.

## Settings

On a shared server, the settings are in a file, which has some that the command doesn't ask about. For your own virtual desktops, it is
`~/.config/fae/openid.toml`.

```toml title="/etc/fae/openid.toml"
name = "Example Corp"                       # on the button: "Sign in with Example Corp"
issuer = "https://id.example.com/realms/example"
client = "fae"
secret-file = "/etc/fae/openid.secret"      # only root should be able to read it

# The rest is optional.
passwords = false                           # no passwords next to this
scopes = ["profile", "email"]
person-claim = "preferred_username"         # says who someone is
groups-claim = "groups"                     # says which groups they are in
domain = "example.com"                      # zoe@example.com uses the Linux account zoe
```

:::caution
For `person-claim`, choose something that people can't change themselves at the provider. Otherwise, they could become someone else.
:::
