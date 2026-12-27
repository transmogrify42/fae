---
title: Ports
description: Which ports to open in the firewall.
---

To connect to a server, its firewall has to allow the port that you use:

| Port | Used for |
| --- | --- |
| 443 | A [shared server](/fae/administration/server/setup/), and the connections from a [gateway](/fae/administration/clusters/gateway/) to its servers |
| 8443 | Your own virtual desktops [by name](/fae/desktops/managing/), such as `fae server:work`. You can choose another port |
| 8000 plus the number of a virtual desktop | One virtual desktop by its number. For `fae server:32`, this is 8032 |
| 22 | Addresses that begin with `ssh://` |

Open the port for both UDP and TCP, except port 22, which needs only TCP. UDP makes the picture smoother on poor networks. TCP is used where a network blocks UDP. All connections are encrypted.

The commands for the firewall are in [Troubleshooting](/fae/troubleshooting/#the-server-doesnt-respond).
