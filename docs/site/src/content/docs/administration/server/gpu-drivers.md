---
title: GPU drivers
description: Use a server's GPU to make 3D programs and video faster.
---

Fae uses the server's GPU for two things: to draw 3D programs such as CAD and Blender, and to compress the picture that is sent to you. Both also work without a GPU, but then the processor has to do it, and large or moving pictures feel slower.

If the GPU's driver is installed, Fae uses it by itself, and you don't have to set anything up. To check, run this on the server:

```sh
fae probe
```

You get a list of the GPUs that are ready to use. If there is a problem with one, you also see how to fix it.

## NVIDIA

Install NVIDIA's own driver from your distribution. If `fae probe` still doesn't show the GPU, change this setting of the driver, and restart the server:

```sh
echo "options nvidia-drm modeset=1" | sudo tee /etc/modprobe.d/nvidia-drm.conf
```

NVIDIA limits how many pictures some GPUs can compress at the same time, which matters if many people use the server. When the limit is reached, the processor does it for the others. To find out the limit of your GPU, run `fae probe --sessions` while nobody uses the server.

## AMD and Intel

Install Mesa with its Vulkan drivers, or the driver for VA-API.

:::note
AMD and Intel GPUs haven't been tested on real hardware yet.
:::

## Choosing a GPU

If the server has several GPUs, a virtual desktop uses the first one. To use another, for example to keep the first one free for calculations, name it when you start:

```sh
fae start --gpu /dev/dri/renderD129
```
