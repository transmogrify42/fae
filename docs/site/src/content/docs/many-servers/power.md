---
title: Turn servers on and off
description: Save money by turning servers off while nobody needs them.
sidebar:
  order: 3
---

A gateway can turn servers off and on. It runs a command of yours, so this works with any cloud, hypervisor or machine:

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

For Amazon EC2, the command could be this script:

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

The command runs as root. It only has to begin the change, and has to exit with an error if that fails.

- A server that uses more than 80% of its processors, memory or GPU counts as full.
- If no server has room, another one is turned on, and the person reads that it takes a few minutes.
- Administrators can turn servers on and off in the [console](/fae/servers/console/).
- A server that hasn't responded for ten minutes, or ever, counts as off. The list can therefore include machines that your
  command creates on demand.
