---
title: Devices
description: Use the sound, camera, smart card and other devices of your own computer in a virtual desktop.
---

You can use the devices of your own computer inside a virtual desktop: your headset, camera, smart card reader and others. Programs there then see them as if they were
plugged into the computer that the desktop runs on, so you can join a video meeting or sign in with your smart card. This page shows how to turn on
each kind, and which ones work in the app and in browsers.

Sound needs no setup. You hear the virtual desktop on your own computer, and **Sound** in the settings turns that off. In a browser, it starts after
your first click or key press.

## Supported devices

| Device | App | Browser | Good to know |
| --- | --- | --- | --- |
| Microphone and camera | Yes | Yes | Fae asks when a program starts to record. Browsers need HTTPS |
| Gamepads | Yes | Yes | Plug one in and press a button. Up to 16 work at once |
| Touch screens | Yes | Yes | With several fingers |
| Pens with pressure | No | Yes | In the app, a pen acts as a mouse |
| Smart cards | Yes | No | The server needs the software for your card, such as OpenSC |
| Security keys | Yes | No | For passkeys, second factors and SSH. On Windows, only administrators can use them |
| 3D mice | Yes | No | For programs that support `spacenavd`, such as Blender and FreeCAD |
| Serial devices | Yes | No | Turn them on under **Devices** in the settings |
| USB devices | Yes | No | Turn them on under **Devices** in the settings |

Except for smart cards, the server needs no extra software. In your own virtual desktops, only you can connect devices. People with control can use gamepads,
touch screens and pens.

## Microphone and camera

Nothing is sent until you agree. When a program in the virtual desktop starts to use your microphone or camera, Fae asks you. While it is in use, a
button at the top of the desktop turns it off and on.

Programs in the virtual desktop call your camera **Your camera**. 32-bit programs, programs from Flatpak, and those that get their cameras from
PipeWire can't see it.

## Smart cards

Leave the card in the reader of your own computer. In the virtual desktop, you can use it to sign in to websites, sign documents or connect over
SSH. If your own computer runs Linux, it needs the package `pcscd`.

## Serial and USB devices

This is for hardware that you program or measure with, such as microcontrollers, debuggers, logic analyzers and Android phones with `adb`.

1. Plug the device into your computer.
2. Open the settings, and turn the device on under **Devices**.

While the virtual desktop has a device, programs on your own computer can't use it. Serial devices appear in the desktop as `/dev/ttyUSB500` and
up.

Webcams, sound cards, disks and keyboards don't work this way. For a disk, [transfer the files](/fae/desktops/files/) instead.

If a device isn't in the list or can't be turned on, your own computer probably doesn't allow it. On Linux, your account needs permission for
it: for serial devices that is often the group `dialout`, and for USB devices a udev rule. On Windows, a USB device needs the
WinUSB driver.
