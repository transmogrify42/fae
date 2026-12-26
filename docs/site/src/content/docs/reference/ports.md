---
title: Ports
description: Which ports Fae uses, and for what.
---

Allow each port that you need for both UDP and TCP. UDP copes better with poor networks. If a network blocks it, Fae uses TCP by itself. Every connection
is encrypted.

| Port | Used for |
| --- | --- |
| 443 | A [shared server](/fae/administration/server/setup/), and between a [gateway](/fae/administration/clusters/gateway/) and its servers |
| 8443, or the one that you choose | [All your own desktops](/fae/desktops/managing/#choose-from-all-your-desktops) at one address |
| 8000 plus the desktop's number, such as 8032 for desktop 32 | A single desktop that someone has started themselves |
| 22, only TCP | SSH, only for addresses that begin with `ssh://` |

[Troubleshooting](/fae/troubleshooting/#nothing-answers) shows how to open them.
