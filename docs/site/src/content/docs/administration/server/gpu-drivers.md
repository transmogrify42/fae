---
title: GPU drivers
description: Check whether Fae can use a server's GPU, and prepare its driver.
---

Fae can use the GPU of the computer that runs the virtual desktops. Programs then draw faster, and the picture is turned into video without keeping the processor busy. For that,
the GPU needs a driver that is set up the right way. This page shows how to check that, and what to do for each kind of GPU. Without a GPU,
everything still works, only slower with 3D or video.

First see which GPUs Fae finds, and which kinds of video each one can make:

```sh
fae probe
```

If your GPU is missing there, look at its driver.

## NVIDIA

The driver's module `nvidia-drm` has to be loaded with `modeset=1`. Some distributions already do that. Otherwise, run this and restart the
computer:

```sh
echo "options nvidia-drm modeset=1" | sudo tee /etc/modprobe.d/nvidia-drm.conf
```

Some GPUs can make only a few videos at once. `fae probe --sessions` counts how many. Don't run it while people work on the server, because it uses
all of them for a moment.

## AMD and Intel

Install Mesa with its Vulkan drivers, or the driver for VA-API. Fae uses Vulkan Video if the GPU can do that, and VA-API otherwise.

:::note
AMD and Intel GPUs haven't been tested on real hardware yet.
:::

## Multiple GPUs

Fae uses the first one. To use another, name it:

```sh
fae start --gpu /dev/dri/renderD129
```
