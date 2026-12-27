---
title: Files and clipboard
description: Copy, transfer files and print between your own computer and the virtual desktop.
---

This page shows how to get things into a virtual desktop and out of it. You can copy text or an image on one side and paste it on the other, upload and download
files, and print on the printer next to you. That needs Fae's help, because the desktop runs on another computer and can't see your own files, clipboard or printer.

All of this is only for you as the virtual desktop's owner. People whom you invite can't do it, even if they have control, unless a
[policy](/fae/administration/security/policies/) lets them.

## Copy and paste

Copy on one side and paste on the other, as you always do. Text with its formatting and images of up to 32 MB work.

In a browser, paste with <kbd>Ctrl</kbd> <kbd>V</kbd>. **Paste** in a program's menu can still have what you copied before, because the browser
gives Fae the new content only when you press the keys.

## File transfer

To send files to the virtual desktop, drop them on its window. They are then in its **Downloads** folder.

To get files from the virtual desktop, or to choose the folder, open **Files** in the panel. If the network fails during a transfer, Fae starts it
again by itself. It asks before it replaces a file.

There are two limits. Whole folders can't be transferred, so put them into an archive first. And in the app on Linux with Wayland, dropping files
doesn't work yet. Use **Files** there.

## Printing

In the virtual desktop, print to the printer **Your-printer**. The document comes to your own computer. A browser shows its print dialog, and
the app opens the document as a PDF that you can print.
