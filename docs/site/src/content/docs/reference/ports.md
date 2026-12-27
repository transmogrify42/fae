---
title: Ports
description: Which ports Fae uses, and for what.
---

To reach a virtual desktop, your connection has to get through the server's firewall. This page lists the ports that Fae uses, so that you know which ones to open. You need only
those for what you use.

Open each port for both UDP and TCP. Fae prefers UDP, because it copes better with poor networks, and uses TCP by itself where a network blocks UDP. Every
connection is encrypted.

| Port | Used for |
| --- | --- |
| 443 | A [shared server](/fae/administration/server/setup/), and between a [gateway](/fae/administration/clusters/gateway/) and its servers |
| 8443, or the one that you choose | [All your own virtual desktops](/fae/desktops/managing/#listing-your-virtual-desktops) at one address |
| 8000 plus the desktop's number, such as 8032 for desktop 32 | A single virtual desktop that someone has started themselves |
| 22, only TCP | SSH, only for addresses that begin with `ssh://` |

[Troubleshooting](/fae/troubleshooting/#the-server-doesnt-respond) shows how to open them.
