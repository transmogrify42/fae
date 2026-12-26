---
title: Network ports
description: Which ports to open, and which protocols they use.
sidebar:
  order: 3
---

| Port | Protocol | Used for |
| --- | --- | --- |
| 443 | UDP and TCP | The managed service, for people and between a gateway and its servers |
| 8000 plus the display number, such as 8032 for `:32` | UDP and TCP | Links and passwords for desktops that people start themselves |
| 8443, or the port that you choose | UDP and TCP | [Your own service](/fae/use/service/) |
| 22 | TCP | SSH, only for addresses that start with `ssh://` |

UDP carries QUIC and WebTransport, which cope best with poor networks. TCP carries HTTPS and WebSocket, for networks that block UDP.
All connections are encrypted.

If data gets lost on the way, TCP works better when programs may use BBR on the server:

```sh
sudo modprobe tcp_bbr
sudo sysctl net.ipv4.tcp_allowed_congestion_control="reno cubic bbr"
```
