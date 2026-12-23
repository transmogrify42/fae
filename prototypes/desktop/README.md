# Desktop prototype

Throwaway code for Phase 2 of the [plan](../../docs/PLAN.md). It runs an X11 desktop
inside a full-screen Xwayland, on a small compositor that draws on the GPU with no
monitor attached.

```sh
cargo run --release -- --screenshot desktop.png --seconds 20 -- dbus-run-session startxfce4
```

It needs Xwayland and the development files for Wayland, xkbcommon, GBM, libdrm and
udev. On NVIDIA, the driver's
`nvidia-drm` module must be loaded with `modeset=1`, or X11 apps are drawn in software.
It refuses to draw in software unless given `--allow-software`.

To check that Chrome really uses the GPU in it, with its sandbox on:

```sh
cargo run --release -- -- dbus-run-session ./check-chrome.py
```

There is no input, streaming or sign-in yet, and any local user can connect to the
display, so don't run it on a shared machine.
