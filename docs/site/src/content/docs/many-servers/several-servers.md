---
title: Connect several servers
description: Give people one address for the desktops on all your servers.
sidebar:
  order: 1
---

A gateway is the one computer that people connect to. It signs them in and starts each desktop on the server with the most
room. All computers run the same service.

## Set it up

1. On the gateway:

   ```sh
   sudo fae service setup
   sudo fae service key
   ```

   The second command prints a command for the servers.

2. On each server, set up the service and run the printed command:

   ```sh
   sudo fae service setup
   sudo fae service trust KEY
   ```

   The last command prints an entry for the gateway.

3. On the gateway, collect the entries in one file:

   ```toml title="/etc/fae/servers.toml"
   [[servers]]
   name = "render-1"                   # what people see
   address = "fae://render-1:443"
   fingerprint = "78a387cf115fdae40e72de06e75b97fa31574529d052d53a9be9ea41fdab275f"
   ```

4. Open port 443 on each server to the gateway, for UDP and TCP. Only the gateway has to be open to people, because all
   connections go through it.

A gateway can have desktops too. Add it to its own list like any other server.

## Where settings belong

| On the gateway | On each server |
| --- | --- |
| Sign-in, banner and page | Accounts, or [automatic accounts](/fae/sign-in/overview/#create-accounts-automatically) |
| [Kinds of desktops](/fae/servers/desktop-kinds/) and who can start them | Policies about what people do in a desktop |
| [Chat rooms](/fae/servers/chat-rooms/) | [Files that follow people](/fae/many-servers/files-that-follow/) |
| `sudo fae service sign-out` | |

In policies, `context.ownDesktops` counts someone's desktops on all servers that respond.

## Good to know

- Desktops keep running when the gateway or a server's service restarts. Clients reconnect on their own.
- If a server is down, people see which one, and can use the others.
- The clocks of the computers can't differ by more than a minute.
- A server accepts whoever its gateway has signed in, except root. The gateway's key, `/etc/fae/gateway.key`, is readable only by
  root. To disconnect a gateway, remove its key from `/etc/fae/gateways.toml` on the server.
