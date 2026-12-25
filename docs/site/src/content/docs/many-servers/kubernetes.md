---
title: Kubernetes
description: Run a pod for each desktop in a Kubernetes cluster.
sidebar:
  order: 4
---

The files in [`deploy/kubernetes`](https://github.com/transmogrify42/fae/tree/main/deploy/kubernetes) set up a gateway that
creates a pod for each desktop and removes it when nobody uses it. The pods aren't privileged.

1. Copy the program `fae` into that folder. Add the programs that people need to `Containerfile`, build both images and push them.
   Write their names in `gateway.yaml` and `pod.yaml`.

2. Create keys and certificates. The first `fae` command prints the key for the next two. The last one prints the fingerprint of
   your pods:

   ```sh
   mkdir -p gateway gateway-certificate servers certificate
   fae() { settings=$1 state=$2; shift 2; podman run --rm --volume "$PWD/$settings:/etc/fae:Z" \
       --volume "$PWD/$state:/var/lib/fae:Z" registry.example.com/fae-gateway:1 fae service "$@"; }
   fae gateway gateway-certificate key
   fae gateway gateway-certificate trust KEY
   fae servers certificate trust KEY
   ```

3. List as many pods as there can be. They all have the same fingerprint:

   ```toml title="gateway/servers.toml"
   [power]
   command = ["sh", "/etc/fae/power.sh"]
   desktops = 1
   ready = 2

   [[servers]]
   name = "desktop-1"
   address = "fae://desktop-1.desktops:443"
   fingerprint = "78a387cf115fdae40e72de06e75b97fa31574529d052d53a9be9ea41fdab275f"
   ```

4. Add the other settings:

   - `gateway`: `pod.yaml`, `power.sh` and the settings of your sign-in provider, such as `openid.toml`
   - `servers`: `accounts.toml` with `create = true`, and `profiles.toml` with `folder = "/srv/profiles"`

5. Create a volume claim named `fae-profiles` for people's files. Many pods write to it, so it needs `ReadWriteMany`.

6. Start the gateway:

   ```sh
   kubectl create secret generic fae-gateway --from-file=gateway
   kubectl create secret generic fae-gateway-certificate --from-file=gateway-certificate
   kubectl create secret generic fae-certificate --from-file=certificate
   kubectl create configmap fae-settings --from-file=servers
   kubectl apply --filename=gateway.yaml
   ```

When a pod is deleted, its desktops end after people's files are copied to the volume. For NVIDIA GPUs, add `nvidia.com/gpu: 1` to the
limits in `pod.yaml`.
