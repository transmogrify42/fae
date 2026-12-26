---
title: Troubleshooting
description: Solve common problems with starting, connecting, sound and devices.
sidebar:
  order: 6
---

## A desktop doesn't start

- **No desktop environment is found.** [Install one](/fae/start/install/#a-desktop-environment-for-the-server), or name a program:
  `fae start -- xterm`.
- **GNOME doesn't start.** It needs a proper login. Connect with SSH as the user who starts the desktop, and don't use `sudo` or `su`.
- **It uses the CPU, although there is a GPU.** `fae probe` shows why. For NVIDIA,
  [load `nvidia-drm` with `modeset=1`](/fae/reference/gpus/#nvidia).

## You can't connect

- **Nothing answers.** Allow the [port](/fae/reference/ports/) in the server's firewall, for UDP and TCP.
- **The server's name isn't found.** Links contain the name that the server has for itself. Replace it with a name or an address that
  your computer can reach.
- **The link doesn't work any more.** It works only on the first computer that opened it. Make a new one with `fae url` or
  `fae share`.
- **The browser shows a warning.** The desktop's certificate is self-signed. [Use one that browsers trust](/fae/servers/certificates/),
  or connect with [`fae tunnel`](/fae/use/connecting/#through-ssh).

## The picture is slow or blurry

Open the settings and choose **Connection**. It shows the delay, the speed and what limits them.

- If the network is slow, turn on **Use less data**.
- If the server is busy, close programs there, or use a GPU.

## There is no sound

- In a browser, click into the desktop first.
- Programs that support only PipeWire or only ALSA are silent. For ALSA, install its PulseAudio plugin on the server.
- Sound is always stereo.

## A program can't reach a desktop's display

Programs in other terminals of the same user can open windows in a desktop:

```sh
DISPLAY=:32 xterm
```

This needs `xauth` on the server. Other users can't open the display.

## Your picture is missing

People have the picture from their sign-in provider, or the one that their account has on the login screen, such as `~/.face`. Guests
have their initials.
