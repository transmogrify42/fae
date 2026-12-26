---
title: GPU drivers
description: Check whether Fae can use a server's GPU, and prepare its driver.
---

With a GPU, programs in a desktop draw faster, and Fae turns the picture into video without keeping the processor busy. Without one, everything
still works on the CPU, and `fae start` tells you so.

See which GPUs Fae finds, and which kinds of video each one can make:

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

## Several GPUs

Fae uses the first one. To use another, name it:

```sh
fae start --gpu /dev/dri/renderD129
```
