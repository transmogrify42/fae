---
title: GPUs
description: Check what a GPU can do, and prepare its driver.
sidebar:
  order: 4
---

```sh
fae probe
```

This lists each GPU, and the video formats that it can encode. `--json` prints the same for programs. `--sessions` also counts
how many videos an NVIDIA GPU can encode at once. Don't use it while another program starts to encode, because it uses up all
sessions for a moment.

Without a usable GPU, desktops use the CPU, and `fae start` says so. A specific GPU can be chosen with
`fae start --gpu /dev/dri/renderD128`.

## NVIDIA

Load the module `nvidia-drm` with `modeset=1`:

```sh
echo "options nvidia-drm modeset=1" | sudo tee /etc/modprobe.d/nvidia-drm.conf
```

Then restart the computer. On some distributions, the driver's package does this for you.

## AMD and Intel

Install Mesa with its Vulkan drivers, or the driver for VA-API. Vulkan Video is used if the GPU supports it, and VA-API otherwise.

:::note
AMD and Intel GPUs haven't been tested on real hardware yet.
:::
