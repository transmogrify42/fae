---
title: Files and clipboard
description: Copy and paste, and transfer files, between your own computer and a virtual desktop.
---

## Copy and paste

Copy text or an image on your own computer and paste it in the virtual desktop, or the other way round. Images can have up to 32 MB.

In a browser, paste with <kbd>Ctrl</kbd> <kbd>V</kbd>, and not with **Paste** in a program's menu. Otherwise, you may get what you copied before.

## File transfer

To send files to the virtual desktop, drop them on its window. They are then in its **Downloads** folder.

To download files, or to upload them to another folder, open **Files** in the panel.

![The file window, with the folders of the virtual desktop.](../../../assets/files.webp)

 If the network fails during a transfer, it starts again by itself. No file is replaced before you confirm it.

To transfer a whole folder, put it into an archive first, such as a zip file. In the app on Linux with Wayland, use **Files** instead of dropping files on the window.

## Other people's access

Your files and clipboard stay private when you share a virtual desktop. Even people with control can't transfer files or copy to their own computer, unless you share a virtual
desktop on a server where a [policy](/fae/administration/security/policies/) allows it.

With control, they can open your files in the virtual desktop, though. So give it only to people whom you trust.
