#!/bin/bash
# gpu.sh: lets the person in the container draw on the NVIDIA GPU, as root in the container. NVIDIA's tools put the driver there, but
# not all the files with which programs find it. run.sh brings the libnvidia-egl ones, which have to be as new as the driver.
libraries=/usr/lib/x86_64-linux-gnu vendors=/usr/share/glvnd/egl_vendor.d platforms=/usr/share/egl/egl_external_platform.d
# The graphics device belongs to a group of the computer outside.
for device in /dev/dri/renderD*; do
    [ -e "$device" ] || continue
    group=$(stat -c %g "$device")
    getent group "$group" >/dev/null || groupadd -g "$group" gpu
    usermod -aG "$group" ubuntu
done
mkdir -p $libraries/gbm $vendors $platforms
[ -e $vendors/10_nvidia.json ] || echo '{"file_format_version":"1.0.0","ICD":{"library_path":"libEGL_nvidia.so.0"}}' >$vendors/10_nvidia.json
for one in 15_nvidia_gbm 20_nvidia_xcb 20_nvidia_xlib; do
    [ -e $platforms/$one.json ] || echo "{\"file_format_version\":\"1.0.0\",\"ICD\":{\"library_path\":\"libnvidia-egl-${one##*_}.so.1\"}}" >$platforms/$one.json
done
mkdir -p /etc/vulkan/icd.d
[ -e /etc/vulkan/icd.d/nvidia_icd.json ] || echo '{"file_format_version":"1.0.1","ICD":{"library_path":"libGLX_nvidia.so.0","api_version":"1.4.0"}}' >/etc/vulkan/icd.d/nvidia_icd.json
[ -e $libraries/gbm/nvidia-drm_gbm.so ] || ln -s ../libnvidia-allocator.so.1 $libraries/gbm/nvidia-drm_gbm.so
ldconfig
