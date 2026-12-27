---
title: Gateway
description: Give people one address for the virtual desktops on several servers.
---

A gateway puts several servers behind one address. You need it when one [shared server](/fae/administration/server/setup/) is no longer enough for everyone. People connect to the
gateway and sign in there, and it starts each virtual desktop on the server with the most room. They don't have to know which server that is.

The gateway is a computer with Fae, like the servers. It can be small and needs no GPU, because the virtual desktops run on the servers. This page shows how to
set it up and connect the servers to it.

## Setup

1. On the gateway, set up Fae [as on any shared server](/fae/administration/server/setup/), and make a key. This prints a command for the
   servers:

   ```sh
   sudo fae service setup
   sudo fae service key
   ```

2. On each server, set up Fae and run that command, which has the key at its end:

   ```sh
   sudo fae service setup
   sudo fae service trust KEY
   ```

   It prints an entry for the list on the gateway.

3. On the gateway, collect the entries in one file:

   ```toml title="/etc/fae/servers.toml"
   [[servers]]
   name = "render-1"                   # what people see
   address = "fae://render-1:443"
   fingerprint = "78a387cf115fdae40e72de06e75b97fa31574529d052d53a9be9ea41fdab275f"
   ```

4. Let the gateway reach port 443 on each server, for UDP and TCP. People only need to reach the gateway, because all connections go through it.

If the gateway should have virtual desktops too, add it to its own list like the others.

## Home folders

People can get a different server each time. For their files to be there, put the home folders on storage that all servers share, such as NFS. Fae doesn't copy
files between servers.

Everyone also needs an account with the same user ID on each server. A directory such as Active Directory or FreeIPA takes care of that, or
[Fae creates the accounts](/fae/administration/users/managing-users/#linux-accounts).

## Settings

| On the gateway | On each server |
| --- | --- |
| [How people sign in](/fae/administration/server/setup/#sign-in-methods), and the sign-in page | [Linux accounts](/fae/administration/users/managing-users/#linux-accounts) |
| [Blocks, groups and signing people out](/fae/administration/users/managing-users/) | [Policies](/fae/administration/security/policies/) about what people do in a virtual desktop |
| [Desktop types](/fae/administration/server/desktop-types/) and policies about who can start them | [Recording settings](/fae/administration/security/recording-settings/) |
| Policies about the [admin console](/fae/administration/server/admin-console/) | [GPU drivers](/fae/administration/server/gpu-drivers/) |

## Failures

Virtual desktops keep running if the gateway or the service on a server restarts, and the app and browsers connect again by themselves. If a server is down, people see which one
and can use the others.

If the servers refuse the gateway, compare their clocks. They can't differ by more than a minute.

## Removal

If you no longer use or trust a gateway, remove its key from `/etc/fae/gateways.toml` on each server. Until then, the servers accept everyone whom the
gateway has signed in, except root. So keep the file `/etc/fae/gateway.key` on the gateway safe.
