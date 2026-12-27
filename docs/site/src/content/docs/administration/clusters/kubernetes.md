---
title: Kubernetes
description: Run each virtual desktop in a pod of its own.
---

If your organization already has a Kubernetes cluster, you can run virtual desktops in it instead of on separate servers. Each virtual desktop gets a pod of its own. A [gateway](/fae/administration/clusters/gateway/) in the cluster creates the pod when someone starts a virtual desktop, and deletes it when nobody needs it any more.

This page is for people who know Kubernetes. The pods don't have to be privileged. If you don't have a cluster yet, a [shared server](/fae/administration/server/setup/) is much easier to set up.

All files are in the folder [`deploy/kubernetes`](https://github.com/transmogrify42/fae/tree/main/deploy/kubernetes). Copy it, and work in your copy.

## 1. Build the images

You need one image for the gateway and one for the virtual desktops:

1. Copy the program `fae` into the folder.
2. Add the programs that people need in their virtual desktops to `Containerfile`.
3. Build both images and push them to your registry. The commands are at the top of `Containerfile`.
4. Write the names of the images into `gateway.yaml` and `pod.yaml`.

## 2. Create the keys

The gateway and the pods have to trust each other. These commands create a key for the gateway, and a certificate for the pods. The first `fae` command shows the key, which you write in place of `KEY` in the other two. The last one shows the fingerprint of the pods, which you need in the next step:

```sh
mkdir -p gateway gateway-certificate servers certificate
fae() { settings=$1 state=$2; shift 2; podman run --rm --volume "$PWD/$settings:/etc/fae:Z" \
    --volume "$PWD/$state:/var/lib/fae:Z" registry.example.com/fae-gateway:1 fae service "$@"; }
fae gateway gateway-certificate key
fae gateway gateway-certificate trust KEY
fae servers certificate trust KEY
```

## 3. Write the settings

The settings of the gateway are in the folder `gateway`. List as many pods as there can be at the same time, all with the same fingerprint. With `ready`, two pods are always waiting, so that a virtual desktop opens at once:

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

Copy `pod.yaml` and `power.sh` into the same folder, and the settings for your [sign-in method](/fae/administration/server/setup/#sign-in-methods), such as `openid.toml`.

The settings of the pods are in the folder `servers`. Each pod needs a Linux account for the person who uses it, so let Fae create them:

```toml title="servers/accounts.toml"
create = true
```

## 4. Add storage for home folders

When a pod is deleted, everything in it is lost. So people's home folders have to be on a volume. Create a volume claim with the name `fae-homes`, which `pod.yaml` mounts at `/home`. All pods use it at the same time, so it needs the access mode `ReadWriteMany`.

## 5. Start the gateway

Save the settings in the cluster, and start the gateway:

```sh
kubectl create secret generic fae-gateway --from-file=gateway
kubectl create secret generic fae-gateway-certificate --from-file=gateway-certificate
kubectl create secret generic fae-certificate --from-file=certificate
kubectl create configmap fae-settings --from-file=servers
kubectl apply --filename=gateway.yaml
```

## GPUs

To give each virtual desktop an NVIDIA GPU, add `nvidia.com/gpu: 1` to the limits in `pod.yaml`.
