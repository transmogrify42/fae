---
title: Ports
description: Which ports to open in the firewall.
---

If you can't connect to a virtual desktop, a closed port is the usual reason. Open the ports for what you use in the server's firewall.

Open each port for both UDP and TCP. UDP is faster on poor networks, and TCP is there for networks that block UDP. Every connection is encrypted.

| Port | Used for |
| --- | --- |
| 443 | A [shared server](/fae/administration/server/setup/), and between a [gateway](/fae/administration/clusters/gateway/) and its servers |
| 8443, or the one that you choose | [All your own virtual desktops](/fae/desktops/managing/#listing-virtual-desktops) at one address |
| 8000 plus the desktop's number, such as 8032 for desktop 32 | A single virtual desktop that someone has started themselves |
| 22, only TCP | SSH, only for addresses that begin with `ssh://` |

[Troubleshooting](/fae/troubleshooting/#the-server-doesnt-respond) shows how to open them.
