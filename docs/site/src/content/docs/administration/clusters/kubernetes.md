---
title: Kubernetes
description: Run each virtual desktop in a pod of its own.
---

Run virtual desktops in Kubernetes, each in a pod of its own. A
[gateway](/fae/administration/clusters/gateway/) in the cluster creates a pod when someone starts a virtual desktop, and deletes it when nobody uses it any more. The pods
don't need to be privileged.

You need to know Kubernetes already. The files that you need are
in [`deploy/kubernetes`](https://github.com/transmogrify42/fae/tree/main/deploy/kubernetes). Copy that folder, and work in your copy.

## Images

1. Copy the program `fae` into the folder.
2. Add the programs that people need to `Containerfile`.
3. Build both images and push them to your registry. The commands are at the top of `Containerfile`.
4. Write the names of the images in `gateway.yaml` and `pod.yaml`.

## Keys and certificates

Make the gateway's key, and a certificate for your pods. The first `fae` command prints the key for the next two, and the last one prints the fingerprint of the pods:

```sh
mkdir -p gateway gateway-certificate servers certificate
fae() { settings=$1 state=$2; shift 2; podman run --rm --volume "$PWD/$settings:/etc/fae:Z" \
    --volume "$PWD/$state:/var/lib/fae:Z" registry.example.com/fae-gateway:1 fae service "$@"; }
fae gateway gateway-certificate key
fae gateway gateway-certificate trust KEY
fae servers certificate trust KEY
```

## Configuration

In `gateway`, list as many pods as there can be at once. They all have the same fingerprint:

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

Put `pod.yaml` and `power.sh` next to it, and the settings for [how people sign in](/fae/administration/server/setup/#sign-in-methods), such as
`openid.toml`.

In `servers`, turn on automatic Linux accounts:

```toml title="servers/accounts.toml"
create = true
```

## Home folders

Create a volume claim named `fae-homes` for people's home folders, because a pod is deleted with everything in it. All pods use the claim at the same time, so it needs
`ReadWriteMany`. `pod.yaml` mounts it at `/home`.

## Deployment

Hand the settings to the cluster, and start the gateway:

```sh
kubectl create secret generic fae-gateway --from-file=gateway
kubectl create secret generic fae-gateway-certificate --from-file=gateway-certificate
kubectl create secret generic fae-certificate --from-file=certificate
kubectl create configmap fae-settings --from-file=servers
kubectl apply --filename=gateway.yaml
```

For NVIDIA GPUs, add `nvidia.com/gpu: 1` to the limits in `pod.yaml`.
