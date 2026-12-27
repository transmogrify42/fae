---
title: Desktop types
description: Offer people a choice of virtual desktops, and run them in containers.
---

Desktop types let you offer people on a shared server a choice of virtual desktops. Without them, everyone gets the same kind, the one that is installed there. For
example, you could have a simple virtual desktop for office work, and one with CAD programs that runs only on servers with a strong GPU. People pick one
when they start a virtual desktop. A type can also be a container image, so that everyone gets exactly the same programs.

You list the types in a file on the server, or on the [gateway](/fae/administration/clusters/gateway/) if you have one:

```toml title="/etc/fae/pools.toml"
[[pools]]
name = "Office"                     # what people choose

[[pools]]
name = "CAD"
servers = ["render-1", "render-2"]  # default: all servers
command = ["startxfce4"]            # default: the installed desktop environment
```

## Access

People see only the types that they may start, and if there is just one, nobody asks them. This [policy](/fae/administration/security/policies/)
keeps CAD for engineers:

```cedar title="/etc/fae/policy.cedar"
forbid (principal, action == Fae::Action::"start", resource)
when { context has pool && context.pool == "CAD" }
unless { principal in Fae::Group::"engineers" };
```

With a gateway, this one belongs there too.

Fae doesn't divide up a server's processors and memory. systemd can do that for each person, with `CPUQuota=` and `MemoryMax=` for
`user-.slice`.

## Containers

A container has all programs of a virtual desktop in one image. Everyone gets the same ones on every server, and you can change them without touching the
servers. Name the image instead of a command:

```toml title="/etc/fae/pools.toml"
[[pools]]
name = "CAD"
image = "registry.example.com/cad:2026.1"
options = ["--volume=/projects:/projects"]  # optional: more options for Podman
```

This makes a small image with Xfce:

```dockerfile title="Containerfile"
FROM rockylinux/rockylinux:10
RUN dnf install -y dbus-daemon epel-release && dnf install -y xfce4-session xfdesktop xfwm4 xfce4-panel
CMD ["dbus-run-session", "startxfce4"]
```

People find their own files in the virtual desktop, and those stay. Everything else that they change in it is gone when it ends, because each virtual desktop
starts fresh from the image.

To change the programs, build the image with a new tag, and write that tag in `pools.toml`. To go back, write the old one. Virtual desktops that are open
keep the image that they have.

Try an image on your own before you offer it:

```sh
fae start --image registry.example.com/cad:2026.1
```

### Container requirements

- Podman. Containers run as the person who uses them, without root and without `--privileged`.
- A range of user IDs for each account in `/etc/subuid` and `/etc/subgid`. `useradd` adds one by itself.
- An image whose glibc is at least as new as the one in Red Hat Enterprise Linux 8.
- For NVIDIA GPUs, the NVIDIA Container Toolkit, and this command once on each server:

  ```sh
  sudo nvidia-ctk cdi generate --output=/etc/cdi/nvidia.yaml
  ```

Podman keeps images in people's homes, which doesn't work if those are on network storage. Then choose another place:

```toml title="/etc/containers/storage.conf"
[storage]
rootless_storage_path = "/var/tmp/containers-$UID"
```
