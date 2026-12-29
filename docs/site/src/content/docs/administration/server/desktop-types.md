---
title: Desktop types
description: Offer people a choice of virtual desktops, and run them in containers.
---

Not everyone on a shared server needs the same virtual desktop. With desktop types, you can offer a small one for office work and another one with CAD programs, which only runs on the servers with a strong GPU. People choose a type when they start a virtual desktop.

If you don't set up any types, everyone gets the desktop environment that is installed on the server.

## Adding types

List the types in this file on the server. If you have a [gateway](/fae/administration/clusters/gateway/), put it there instead:

```toml title="/etc/fae/pools.toml"
[[pools]]
# What people choose
name = "Office"

[[pools]]
name = "CAD"
# Default: all servers
servers = ["render-1", "render-2"]
# Default: the installed desktop environment
command = ["startxfce4"]
```

## Access

With a [policy](/fae/administration/security/policies/), you decide who can use which type. With this one, only the group `engineers` can start CAD, and nobody else sees it in the list:

```cedar title="/etc/fae/policy.cedar"
forbid (principal, action == Fae::Action::"start", resource)
when { context has pool && context.pool == "CAD" }
unless { principal in Fae::Group::"engineers" };
```

If you have a gateway, put the policy there too.

## Containers

If you have many servers, it is a lot of work to keep the same programs installed on all of them. Instead, you can put the programs into a container image, and run a desktop type from it. When you change the image, the programs change on all servers.

Write the name of the image instead of a command:

```toml title="/etc/fae/pools.toml"
[[pools]]
name = "CAD"
image = "registry.example.com/cad:2026.1"
# Optional: more options for Podman
options = ["--volume=/projects:/projects"]
```

An image needs a desktop environment and the programs that you want to offer. This is a small one with only Xfce:

```dockerfile title="Containerfile"
FROM rockylinux/rockylinux:10
RUN dnf install -y dbus-daemon epel-release && dnf install -y xfce4-session xfdesktop xfwm4 xfce4-panel
CMD ["dbus-run-session", "startxfce4"]
```

People have their home folder in the virtual desktop, so their files are kept. Everything else that they change is deleted when the virtual desktop ends, because each one starts fresh from the image.

To change the programs, build the image with a new tag, such as `2026.2`, and write that tag into `pools.toml`. Virtual desktops that are open keep the old image until they end.

You can try an image yourself before you offer it:

```sh
fae start --image registry.example.com/cad:2026.1
```

### Container requirements

- Podman on each server. Containers run with the account of the person who uses them, not as root.
- A range of user IDs for each account in `/etc/subuid` and `/etc/subgid`. For accounts made with `useradd`, it is there already.
- An image whose glibc is at least as new as the one in Red Hat Enterprise Linux 8.
- For NVIDIA GPUs, the NVIDIA Container Toolkit, and this command once on each server:

  ```sh
  sudo nvidia-ctk cdi generate --output=/etc/cdi/nvidia.yaml
  ```

Podman keeps images in people's home folders. If those are on network storage, that doesn't work, so choose a folder on the server's own disk:

```toml title="/etc/containers/storage.conf"
[storage]
rootless_storage_path = "/var/tmp/containers-$UID"
```

## Limits for each person

On a shared server, one person's programs can slow down everyone else. systemd can limit how much of the processor and memory each person gets. This file allows everyone up to four processor cores and 16 GB of memory:

```ini title="/etc/systemd/system/user-.slice.d/limits.conf"
[Slice]
# 100% is one core
CPUQuota=400%
MemoryMax=16G
```

The limits apply to all virtual desktops of a person together, and to their SSH sessions. To use them, run:

```sh
sudo systemctl daemon-reload
```

When a person's programs need more memory than that, Linux ends the program that uses the most. The virtual desktop and its other programs usually keep running.
