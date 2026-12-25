---
title: Sound, camera and devices
description: Use your microphone, camera, gamepad, smart card and USB devices in a desktop.
sidebar:
  order: 5
---

A desktop plays its sound on your computer. Turn it off with **Sound** in the settings. In a browser, sound starts after
your first click or key press.

Nothing has to be installed on the server for the devices on this page, unless the table says so.

| Device | App | Browser | Good to know |
| --- | --- | --- | --- |
| Microphone and camera | Yes | Yes | A question appears when a program starts to record. Browsers need HTTPS |
| Gamepads | Yes | Yes | Plug one in and press a button. Up to 16 work at once |
| Touch screens | Yes | Yes | Several fingers work. macOS has none |
| Pens with pressure | No | Yes | In the app, a pen acts as a mouse |
| Smart cards | Yes | No | The server needs your card's software, such as OpenSC |
| Security keys | Yes | No | For passkeys, second factors and SSH. On Windows, only administrators can use them |
| 3D mice | Yes | No | For programs that support `spacenavd`, such as Blender and FreeCAD |
| Serial devices | Yes | No | Turn them on under **Devices** in the settings |
| USB devices | Yes | No | Turn them on under **Devices** in the settings |

By default, only the desktop's owner can use these devices, apart from gamepads, touch and pens. Those need only control.

## Microphone and camera

When a program in the desktop starts to record, a question appears. While the program records, a button at the top turns the
microphone or camera off and on. Programs find the camera as **Your camera**. It isn't available to 32-bit programs, to
programs in Flatpak, or to programs that get their cameras from PipeWire.

## Smart cards

Your computer reads the card, and programs in the desktop use it to sign in, sign documents or connect over SSH. If your
computer runs Linux, install `pcscd` on it.

## Serial and USB devices

1. Plug the device into your computer.
2. Open the settings and turn the device on under **Devices**.

While the desktop uses a device, other programs on your computer can't. In the desktop, serial devices appear as
`/dev/ttyUSB500` and up.

USB works for devices that come with their own program, such as Android phones with `adb`, programmers, debuggers and logic
analyzers. It doesn't work for webcams, sound cards, disks and keyboards.

- On Linux, your account needs permission for the device. For serial devices, that is often the group `dialout`. For USB
  devices, install the udev rule for the device on your own computer.
- On Windows, a USB device needs the WinUSB driver.

## Connect a script to your computer

A channel connects a program in the desktop to a command on your computer. This one shows notifications from the desktop:

```sh
fae connect work --channel notify='notify-send -- "$(cat)"'
```

Then, in the desktop:

```sh
echo "The build is done" | fae channel notify
```

The command reads whatever the program sends, and its output goes back to the program. The desktop can't choose which command
runs. It does choose what the command reads, so don't pass that text to a shell.
