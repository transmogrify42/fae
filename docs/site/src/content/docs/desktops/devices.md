---
title: Local devices
description: Use your own microphone, camera, printer, smart card and USB devices in a virtual desktop.
---

You can use your own headset, camera, printer and other devices in a virtual desktop, for example to join a video meeting, print a drawing, or sign in with a smart card.

Which ones work depends on whether you use the Fae app or a browser:

| Device | App | Browser |
| --- | --- | --- |
| Speakers, microphone, camera and printer | Yes | Yes |
| Gamepads and touch screens | Yes | Yes |
| Pens with pressure | No | Yes |
| 3D mice | Yes | No |
| Smart cards and security keys | Yes | No |
| Serial and USB devices | Yes | No |

## Sound

You hear the virtual desktop through your own speakers or headphones. In a browser, click into the virtual desktop once to start the sound. To turn it off, use **Forward remote desktops sound** in the settings, under **Sound and devices**. In a browser, it is under **Sound**.

## Microphone and camera

Start the meeting or recording in the virtual desktop as usual. At the top of the window, you are asked whether the program may use your microphone or camera. Nobody can hear or see you before you choose **Allow**:

![A question at the top of the window: Cheese wants to use your camera, with the button Allow. Afterwards, a green button turns the camera off and on.](../../../assets/allow-camera.webp)

If the program has a list of microphones or cameras, choose **Your microphone** and **Your camera**. Is your camera missing from the list? If you installed the program from Flatpak, install it from the
packages of your Linux distribution instead. The camera doesn't work in 32-bit programs, or in those that only support PipeWire.

## Printing

Print from any program, and choose the printer **Your-printer**. In a browser, the print dialog of your own computer opens. In the app, the document opens as a PDF, which you then print.

## Gamepads, pens and 3D mice

Plug in a gamepad and press one of its buttons, and you can play or steer with it in the virtual desktop. Touch screens and pens work without any setup. To draw with pen pressure, open the virtual desktop in a browser. In the app, a pen works like a mouse.

A 3D mouse works in programs that support `spacenavd`, such as Blender and FreeCAD.

## Smart cards and security keys

Use the card in your own reader to sign in to websites, sign documents or connect over SSH from the virtual desktop. The software for your card, such as OpenSC, has to be installed on the server. If your own
computer runs Linux, also install the package `pcscd` on it.

Security keys work for passkeys, second factors and SSH. On Windows, you have to run the Fae app as an administrator to use one.

## Serial and USB devices

You can program a microcontroller, use a debugger or logic analyzer, or reach an Android phone with `adb`, while the device is plugged into your own computer:

1. Plug in the device.
2. In the Fae app, move the pointer to the top edge of the window, choose **Settings** in the toolbar, then **Sound and devices**, and turn the device on.

Serial devices are at `/dev/ttyUSB500` and up in the virtual desktop. While a device is turned on, other programs on your own computer can't use it.

If you get a message that you don't have permission, it depends on your own computer:

- **Serial device on Linux:** add your account to the group `dialout`, and sign in again.
- **USB device on Linux:** add a udev rule that gives your account access.
- **USB device on Windows:** install the WinUSB driver for the device.

Webcams, headsets and disks don't work this way. For files on a disk, [upload them](/fae/desktops/files/#uploading-files).

## Shared virtual desktops

When you [share a virtual desktop](/fae/collaboration/sharing/), people with control can use their own gamepads, touch screens and pens in it. All other devices work only for you.
