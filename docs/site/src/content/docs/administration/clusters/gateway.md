---
title: Gateway
description: Give people one address for the virtual desktops on several servers.
---

If one [shared server](/fae/administration/server/setup/) is no longer enough for everyone, you can add more servers and put a gateway in front of them. People still use a single address. They sign in at the gateway, and each new virtual desktop starts on the server that is least busy.

![People connect to the gateway, which connects them to one of three servers.](../../../../assets/gateway.webp)

The gateway is another computer with Fae. It can be small and doesn't need a GPU, because the virtual desktops run on the servers.

## Setup

The servers have to trust the gateway, and the gateway has to know the servers. Do this once for each server:

1. On the gateway, [install Fae](/fae/start/install/), set it up like a shared server, and create a key:

   ```sh
   sudo fae service setup
   sudo fae service key
   ```

   The last command shows the key, and the command that you run on the servers.

2. On each server, install Fae, set it up, and trust the gateway. Write the key in place of `KEY`:

   ```sh
   sudo fae service setup
   sudo fae service trust KEY
   ```

   You get an entry for the gateway's list of servers.

3. On the gateway, copy the entries of all servers into this file:

   ```toml title="/etc/fae/servers.toml"
   [[servers]]
   name = "render-1"  # what people see
   address = "fae://render-1:443"
   fingerprint = "78a387cf115fdae40e72de06e75b97fa31574529d052d53a9be9ea41fdab275f"
   ```

4. In the firewall of each server, allow port 443 for UDP and TCP from the gateway. People only have to reach the gateway, because all their connections go through it.

People now open `https://gateway` or enter `gateway` in the app, with the name of your gateway. If virtual desktops should run on the gateway too, add it to its own list.

## Home folders

People may get another server each time, but want to see the same files. So put the home folders on storage that all servers use, such as NFS.

For this, everyone needs an account with the same user ID on each server. If you don't have a directory such as Active Directory or FreeIPA, you can let Fae [create the accounts](/fae/administration/users/managing-users/#linux-accounts).

## Settings

The gateway decides who can sign in and what they can start. The servers decide what people can do in a virtual desktop:

| On the gateway | On each server |
| --- | --- |
| [How people sign in](/fae/administration/server/setup/#sign-in-methods), and the sign-in page | [Linux accounts](/fae/administration/users/managing-users/#linux-accounts) |
| [Blocks, groups and signing people out](/fae/administration/users/managing-users/) | [Policies](/fae/administration/security/policies/) about what people do in a virtual desktop |
| [Desktop types](/fae/administration/server/desktop-types/) and policies about who can start them | [Recording settings](/fae/administration/security/recording-settings/) |
| Policies about the [admin console](/fae/administration/server/admin-console/) | [GPU drivers](/fae/administration/server/gpu-drivers/) |

## Failures

If the gateway fails or restarts, all virtual desktops keep running. People are connected again when it is back, or when a [second gateway](#a-second-gateway) takes over. If a server is down, people see which one, and can start a virtual desktop on another server.

If nobody can open a virtual desktop through the gateway, compare the clocks of all computers. They can't differ by more than a minute.

## A second gateway

While the gateway is down, nobody can reach their virtual desktop. A second gateway can take over within a few seconds. Both share one IP address, which the program `keepalived` moves to the second gateway when the first one fails.

1. Install Fae on a second computer in the same network, and run `sudo fae service setup` there. People have to be able to sign in on it with the same accounts.

2. Copy the settings, the gateway's key and its certificate from the first gateway. Repeat this after every change, including blocks, groups and policies. Otherwise, someone who is blocked on one gateway can still sign in at the other:

   ```sh
   sudo rsync --archive --relative --delete /etc/fae /var/lib/fae root@gateway-2:/
   ```

3. On the second gateway, restart Fae so that it uses the copied certificate:

   ```sh
   sudo systemctl restart fae
   ```

4. Choose a free IP address in the network, and point the name that people use to it in DNS.

5. Install `keepalived` on both gateways. Write this file on both, with that address and the name of the network interface:

   ```text title="/etc/keepalived/keepalived.conf"
   global_defs {
       enable_script_security
       script_user nobody
   }

   vrrp_script fae {
       script "/usr/bin/curl --silent --insecure --max-time 2 --output /dev/null https://127.0.0.1"
       interval 2
       fall 2
   }

   vrrp_instance gateway {
       interface eth0
       virtual_router_id 51
       state BACKUP
       nopreempt
       virtual_ipaddress {
           192.0.2.10/24
       }
       track_script {
           fae
       }
   }
   ```

6. Start it on both:

   ```sh
   sudo systemctl enable --now keepalived
   ```

The gateways find each other with the VRRP protocol, so a firewall between them has to let it through. Many cloud networks don't, and have their own way to move an address.

When the second gateway takes over, all virtual desktops keep running. People sign in again and are back in the same virtual desktop. When the first gateway returns, the address stays where it is, so nobody is interrupted again.

## The gateway's key

The servers trust whoever has the gateway's key. With it, someone could sign in to them as any person except root. So protect the file `/etc/fae/gateway.key` on the gateway.

If the key was stolen, or if you don't need the gateway any more, remove its key from `/etc/fae/gateways.toml` on each server.
