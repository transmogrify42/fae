---
title: Kubernetes
description: Run each desktop in a pod of its own.
---

If your organization runs everything in Kubernetes, desktops can run there too. A [gateway](/fae/administration/clusters/gateway/) creates a pod for each desktop
and deletes it when nobody uses it any more, with [autoscaling](/fae/administration/clusters/autoscaling/). The pods aren't privileged.

The folder [`deploy/kubernetes`](https://github.com/transmogrify42/fae/tree/main/deploy/kubernetes) has the files for this. Copy it, and work in your copy.

## Build the images

1. Copy the program `fae` into the folder.
2. Add the programs that people need to `Containerfile`.
3. Build both images and push them to your registry. The commands are at the top of `Containerfile`.
4. Write the names of the images in `gateway.yaml` and `pod.yaml`.

## Make the keys and certificates

The first `fae` command prints the key for the next two. The last one prints the fingerprint of your pods.

```sh
mkdir -p gateway gateway-certificate servers certificate
fae() { settings=$1 state=$2; shift 2; podman run --rm --volume "$PWD/$settings:/etc/fae:Z" \
    --volume "$PWD/$state:/var/lib/fae:Z" registry.example.com/fae-gateway:1 fae service "$@"; }
fae gateway gateway-certificate key
fae gateway gateway-certificate trust KEY
fae servers certificate trust KEY
```

## Write the settings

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

Put `pod.yaml` and `power.sh` next to it, and the settings for [how people sign in](/fae/administration/server/setup/#choose-how-people-sign-in), such as
`openid.toml`.

In `servers`, let Fae make the accounts:

```toml title="servers/accounts.toml"
create = true
```

## Keep people's files

A pod is deleted with everything in it, so people's home folders have to be somewhere else. Create a volume claim named `fae-homes`. All pods use it at
the same time, so it needs `ReadWriteMany`. `pod.yaml` mounts it at `/home`.

## Start it

```sh
kubectl create secret generic fae-gateway --from-file=gateway
kubectl create secret generic fae-gateway-certificate --from-file=gateway-certificate
kubectl create secret generic fae-certificate --from-file=certificate
kubectl create configmap fae-settings --from-file=servers
kubectl apply --filename=gateway.yaml
```

For NVIDIA GPUs, add `nvidia.com/gpu: 1` to the limits in `pod.yaml`.
