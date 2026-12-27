---
title: Files and clipboard
description: Copy and paste, upload and download between your own computer and a virtual desktop.
---

A virtual desktop has its own files, stored on the server. When you save a document there, or download something in its web browser, it isn't on your own computer. Copy and paste is
the quickest way to move text and images between the two. For files, upload and download them.

## Copy and paste

Copy text or an image on your own computer, and paste it in a program in the virtual desktop. The other direction works too. Bold text, links and other formatting are kept, and an image can be
up to 32 MB.

:::tip
In a browser, always paste with <kbd>Ctrl</kbd> <kbd>V</kbd>, or <kbd>Command</kbd> <kbd>V</kbd> on a Mac. If you choose **Paste** from a program's menu, you may get something that you copied earlier.
:::

You can't copy and paste files themselves.

## Uploading files

Drag files from your own computer onto the virtual desktop. They are saved in its **Downloads** folder. In the app on Linux with Wayland, dragging doesn't work yet.

To choose a different folder, move the pointer to the top edge of the window and choose **Files** in the toolbar. Open the folder, and then choose **Upload** or drag the files into it:

![The Documents folder in the Files window. Choose Upload to upload to this folder, or a file to download it.](../../../assets/files.webp)

If the folder already has a file with the same name, both are kept, and the new one gets a number, such as `Flight data (2).csv`.

You can only upload files, not folders. To upload a whole folder, compress it to a zip file first.

## Downloading files

Choose **Files** in the toolbar, open the folder, and choose the file to download it to your own computer.

You can close the Files window during a transfer and go on working, but keep the virtual desktop open until it's done. If the connection fails, the transfer starts again when you are connected.

## Shared virtual desktops

When you [share a virtual desktop](/fae/collaboration/sharing/), only you can upload, download, and copy between it and your own computer. On a shared server, the administrator can
[allow this for others](/fae/administration/security/policies/), or forbid it for everyone.

:::caution
People with control can still open and delete your files in the virtual desktop, just as you can.
:::
