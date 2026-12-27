---
title: GPU drivers
description: Use a server's GPU to make 3D programs and video faster.
---

If CAD, Blender or videos feel slow in a virtual desktop, the server's GPU can make them faster. It needs the right driver for that. Without a GPU, everything still works, only slower.

See which GPUs are ready to use:

```sh
fae probe
```

If your GPU is missing there, look at its driver.

## NVIDIA

If `fae probe` doesn't find your GPU although NVIDIA's driver is installed, run this and restart the computer:

```sh
echo "options nvidia-drm modeset=1" | sudo tee /etc/modprobe.d/nvidia-drm.conf
```

Some GPUs can serve only a few connections at once. `fae probe --sessions` counts how many. Don't run it while people work on the server, because it uses all of them for a
moment.

## AMD and Intel

Install Mesa with its Vulkan drivers, or the driver for VA-API.

:::note
AMD and Intel GPUs haven't been tested on real hardware yet.
:::

## Choosing a GPU

If the computer has more than one GPU, virtual desktops use the first. To use another one, name it:

```sh
fae start --gpu /dev/dri/renderD129
```
