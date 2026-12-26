---
title: Files and clipboard
description: Copy, transfer files and print between your own computer and the desktop.
---

The desktop runs on another computer, so your own files, your clipboard and your printer aren't part of it. Fae moves things between the two.

In your own desktops, only you can do this. People whom you invite can't copy, transfer files or print, even if they have control. A
[policy](/fae/administration/security/policies/) can change that.

## Copy and paste

Copy on one side and paste on the other, as you always do. Text with its formatting and images of up to 32 MB work.

In a browser, paste with <kbd>Ctrl</kbd> <kbd>V</kbd>. **Paste** in a program's menu can still have what you copied before, because the browser
gives Fae the new content only when you press the keys.

## Transfer files

To send files to the desktop, drop them on its window. They are then in its **Downloads** folder.

To get files from the desktop, or to choose the folder, open **Files** in the panel. If the network fails during a transfer, Fae starts it
again by itself. It asks before it replaces a file.

There are two limits. Whole folders can't be transferred, so put them into an archive first. And in the app on Linux with Wayland, dropping files
doesn't work yet. Use **Files** there.

## Print

In the desktop, print to the printer **Your-printer**. The document comes to your own computer. A browser shows its print dialog, and
the app opens the document as a PDF that you can print.
