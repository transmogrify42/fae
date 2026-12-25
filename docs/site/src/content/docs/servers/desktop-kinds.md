---
title: Offer kinds of desktops
description: Let people choose between desktops, and run them in containers.
sidebar:
  order: 4
---

By default, people get the desktop environment that is installed. To offer a choice, list the kinds:

```toml title="/etc/fae/pools.toml"
[[pools]]
name = "Office"                     # what people choose

[[pools]]
name = "CAD"
servers = ["render-1", "render-2"]  # default: all servers
command = ["startxfce4"]            # default: the installed desktop environment
```

If you have a gateway, the file belongs there.

## Decide who can start which

People see only the kinds that they can start. With a single kind, there is no question.

```cedar title="/etc/fae/policy.cedar on the gateway"
forbid (principal, action == Fae::Action::"start", resource)
when { context has pool && context.pool == "CAD" }
unless { principal in Fae::Group::"engineers" };
```

```cedar title="/etc/fae/policy.cedar on the servers"
forbid (principal, action == Fae::Action::"start", resource)
when { context.ownDesktops >= 2 };
```

To limit processors and memory for each person, set `CPUQuota=` and `MemoryMax=` for `user-.slice` in systemd.

## Run desktops in containers

A desktop in a container is the same on every server:

```toml title="/etc/fae/pools.toml"
[[pools]]
name = "CAD"
image = "registry.example.com/cad:2026.1"
options = ["--volume=/projects:/projects"]  # optional: more options for Podman
```

```dockerfile title="Containerfile"
FROM rockylinux/rockylinux:10
RUN dnf install -y dbus-daemon epel-release && dnf install -y xfce4-session xfdesktop xfwm4 xfce4-panel
CMD ["dbus-run-session", "startxfce4"]
```

Each desktop starts fresh from the image. People's own files are there and stay. Everything else that was written in the
desktop is deleted when it ends.

To change the desktops, build an image with a new tag and write that tag in `pools.toml`. To go back, write the old one. Open
desktops keep theirs.

### Requirements

- Podman on each server. Containers run as the person, without root and without `--privileged`.
- A range of user IDs for each account in `/etc/subuid` and `/etc/subgid`. `useradd` adds one.
- An image with a glibc that is at least as new as the one in Red Hat Enterprise Linux 8.
- For NVIDIA GPUs, the NVIDIA Container Toolkit, and this command on each server:

  ```sh
  sudo nvidia-ctk cdi generate --output=/etc/cdi/nvidia.yaml
  ```

Podman downloads an image for each person when they first need it on a server. It can't store images on network storage. If homes
are there, choose another place:

```toml title="/etc/containers/storage.conf"
[storage]
rootless_storage_path = "/var/tmp/containers-$UID"
```

To try an image without the service, run `fae start --image IMAGE`.
