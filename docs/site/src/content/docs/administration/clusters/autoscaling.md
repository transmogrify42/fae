---
title: Autoscaling
description: Start servers when people need them, and stop them when nobody does.
---

Turn servers on when people need them, and off when nobody does. This saves money in the cloud, where a server with a GPU costs something for every hour that it runs.

You need a [gateway](/fae/administration/clusters/gateway/) first, and a command that turns your servers on and off. It works with any cloud, and with your own machines.

## Setup

Add this to the list of servers on the gateway:

```toml title="/etc/fae/servers.toml"
[power]
command = ["/usr/local/sbin/power"] # gets "on" or "off", and the server's name
ready = 1                           # servers of each kind that stay on with room for a desktop
idle-minutes = 30                   # how long a server has no desktops before it is turned off
desktops = 20                       # how many a server takes. Default: no limit

[[servers]]
name = "render-1"
address = "fae://render-1:443"
fingerprint = "78a387cf115fdae40e72de06e75b97fa31574529d052d53a9be9ea41fdab275f"
```

Then write the command. For Amazon EC2, it could be this script:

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

The script runs as root. It doesn't have to wait until the server is on, but must exit with an error if something fails.

## Scaling rules

- When someone starts a virtual desktop and no server has room, another server is turned on. The person sees a message that it takes a few minutes, and the virtual desktop
  opens when it is ready.
- A server is full when it has as many virtual desktops as `desktops` allows, or when it uses more than 80% of its processors, memory or GPU.
- A server that has had no virtual desktops for `idle-minutes` is turned off, unless it is one of those that stay `ready`.

A server that hasn't answered for ten minutes counts as off. So the list can also have servers that don't exist yet, and your command creates them when they
are needed.

You can turn servers on and off yourself in the [admin console](/fae/administration/server/admin-console/).
