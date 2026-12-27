---
title: Autoscaling
description: Start servers when people need them, and stop them when nobody does.
---

A server with a GPU costs money for every hour that it runs in the cloud, even at night when nobody uses it. With autoscaling, servers are turned on when people need them, and off when nobody does.

You need a [gateway](/fae/administration/clusters/gateway/), and a command that can turn your servers on and off. It works with every cloud, and with your own computers.

## Setup

Add a section `[power]` to the list of servers on the gateway:

```toml title="/etc/fae/servers.toml"
[power]
# The command that turns servers on and off
command = ["/usr/local/sbin/power"]
# Always keep one server on that has room
ready = 1
# Turn a server off after 30 minutes without virtual desktops
idle-minutes = 30
# At most 20 virtual desktops on each server. Default: no limit
desktops = 20

[[servers]]
name = "render-1"
address = "fae://render-1:443"
fingerprint = "78a387cf115fdae40e72de06e75b97fa31574529d052d53a9be9ea41fdab275f"
```

Then write the command. It gets two values: `on` or `off`, and the name of the server. For Amazon EC2, it could be this script:

```sh title="/usr/local/sbin/power"
#!/bin/sh
case "$2" in
    render-1) id=i-0123456789abcdef0 ;;
    render-2) id=i-0fedcba9876543210 ;;
esac
case "$1" in
    on) aws ec2 start-instances --instance-ids "$id" ;;
    off) aws ec2 stop-instances --instance-ids "$id" ;;
esac
```

The script runs as root. It doesn't have to wait until the server is on, but has to end with an error if something fails.

## Scaling rules

- **Turning on:** if someone starts a virtual desktop and all servers are full, another server is turned on. The person sees that this takes a few minutes, and the virtual desktop opens when the server is ready.
- **Full servers:** a server is full when it has as many virtual desktops as `desktops` allows, or when more than 80% of its processors, memory or GPU are in use.
- **Turning off:** a server is turned off when it had no virtual desktops for the time in `idle-minutes`. With `ready`, some servers stay on anyway. If you use [desktop types](/fae/administration/server/desktop-types/) with different servers, this is the number for each type.

You can also turn servers on and off yourself in the [admin console](/fae/administration/server/admin-console/).

## Creating servers when needed

The list can also contain servers that don't exist yet. A server that hasn't answered for ten minutes counts as off, so your command is called with `on` when it is needed, and can create it. In the same way, it can delete a server instead of only turning it off.
