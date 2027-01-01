---
title: Display
description: Use a virtual desktop in full screen, change its resolution, and open it on a phone.
---

Think of the window as the virtual desktop's monitor. Make it larger, and your programs get more room, while the text stays the same size. In full screen, your own
monitors become the virtual desktop's monitors. If you'd rather have larger text than more room, set the resolution yourself.

## Full screen

| | Linux and Windows | macOS |
| --- | --- | --- |
| On all monitors | <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Enter</kbd> | <kbd>Ctrl</kbd> <kbd>Command</kbd> <kbd>F</kbd> |
| On one monitor | <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Shift</kbd> <kbd>Enter</kbd> | <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>Command</kbd> <kbd>F</kbd> |

Press the same keys again to go back to the smaller window.

In full screen on Linux, press <kbd>Alt</kbd> <kbd>Tab</kbd> to switch between programs in the virtual desktop. In a browser, you can fill only one monitor, and <kbd>Alt</kbd> <kbd>Tab</kbd> switches
between programs on your own computer.

## Scroll speed

If the virtual desktop scrolls too fast or too slowly choose **Settings** in the toolbar, then **Mouse and trackpad**, and move the slider under **Scroll speed**. You can try the speed on the list below it.

## Resolution

Normally, the resolution is the same as the size of the window. On a large monitor, you get a lot of room but small text. With a lower resolution, everything is larger
and less fits:

![The same spreadsheet in the same window. Its text is larger with 1280 × 720 than with Fit to window.](../../../assets/larger.webp)

To change the resolution, move the pointer to the top edge of the window, choose **Settings** in the toolbar, and pick one next to **Resolution**.

The resolution no longer changes with the size of the window. To go back, choose **Fit to window**.

On a high-resolution screen, such as a Mac's Retina display, text can look a little soft. Turn on **Sharpen text** in the settings to use every pixel of your screen.
With GNOME on Wayland, everything stays the same size. With other desktops everything gets smaller, so also raise the scaling in the virtual desktop's own display settings, on a Retina display to 200%.

## Video bitrate

Fae normally aims for 10 Mbit/s for video in Full HD and 15 Mbit/s in 4K, and uses up to 14 and 35 Mbit/s when a lot is moving. On a slower connection, it uses less by itself.

To choose other values, open **Settings** in the toolbar, then **Connection**:

- **Video bitrate:** how much data video uses if your connection allows it. A higher value looks better, and a lower one saves data.
- **Highest video bitrate:** the most data video may use when a lot is moving.

Both only apply to what is moving. When the picture stands still, Fae can use more for a moment to make it perfectly sharp. To limit that as well, use **Connection speed limit**.

On a shared server, the administrator can [set a maximum for everyone](/fae/administration/server/setup/#video-bitrate).

## Phones and tablets

To open the virtual desktop on your phone, go to the settings on your computer, choose **Open on another device**, and scan the QR code with the phone's camera.

The code works once, within 10 minutes. Don't let anyone else scan it, because it can give full control of your virtual desktop.

For a computer without a camera, choose **Copy link** below the code, send the link to yourself, and open it on that computer.

On the phone, you see the whole virtual desktop, so everything is small at first:

- **Zoom and move:** use two fingers.
- **Type:** tap the keyboard button at the top.
- **Open the toolbar:** pull down from the middle of the top edge.
