---
title: Local devices
description: Use the printer, sound, camera, smart card and other devices of your own computer in a virtual desktop.
---

Use the printer, headset, camera, smart card reader and other devices of your own computer in a virtual desktop, for example to join a video meeting there or to sign in
with your smart card.

You hear the sound of the virtual desktop without any setup. In a browser, click into the virtual desktop first. To turn the sound off, use **Sound** in the settings.

## Supported devices

| Device | App | Browser | Good to know |
| --- | --- | --- | --- |
| Microphone and camera | Yes | Yes | You confirm it when a program starts to record |
| Gamepads | Yes | Yes | Plug one in and press a button. Up to 16 work at once |
| Touch screens | Yes | Yes | With several fingers |
| Pens with pressure | No | Yes | In the app, a pen acts as a mouse |
| Smart cards | Yes | No | The server needs the software for your card, such as OpenSC |
| Security keys | Yes | No | For passkeys, second factors and SSH. On Windows, only administrators can use them |
| 3D mice | Yes | No | For programs that support `spacenavd`, such as Blender and FreeCAD |
| Serial devices | Yes | No | Turn them on under **Devices** in the settings |
| USB devices | Yes | No | Turn them on under **Devices** in the settings |

People whom you give control can use their gamepads, touch screens and pens, but can't connect other devices.

## Printing

To print on your own printer, choose the printer **Your-printer** in the virtual desktop. In a browser, the print dialog opens. In the app, the document opens as a PDF that you can print.

## Microphone and camera

Start a call or a recording in any program in the virtual desktop. Choose **Allow** when you are asked for your microphone or camera. Nothing is sent before that. While it is in use, a button at the top of the desktop turns it off and on.

![A camera app in the virtual desktop shows the picture of the webcam.](../../../assets/webcam.webp)

If a program has a list of cameras, choose **Your camera**. If it isn't in the list, the program may come from Flatpak. Install it from your distribution's packages instead.
Programs that support only PipeWire, and 32-bit programs, can't use your camera.

## Smart cards

Sign in to websites, sign documents or connect over SSH in the virtual desktop with the card in your own reader. If your own computer runs Linux, install the package `pcscd` there first.

## Serial and USB devices

Use hardware that you program or measure with, such as microcontrollers, debuggers, logic analyzers and Android phones with `adb`:

1. Plug the device into your computer.
2. Open the settings, and turn the device on under **Devices**.

In the virtual desktop, serial devices are at `/dev/ttyUSB500` and up. To use a device on your own computer again, turn it off in the settings.

This isn't for webcams, headsets and disks. For a disk, [transfer the files](/fae/desktops/files/) instead.

If you can't turn a device on:

- For a serial device on Linux, add your account to the group `dialout`.
- For a USB device on Linux, add a udev rule that gives your account access.
- For a USB device on Windows, install the WinUSB driver for it.
