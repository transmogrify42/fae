---
title: Files and clipboard
description: Upload files to a remote computer, download files from it, and copy and paste in both directions.
---

Files are uploaded to a remote computer, and downloaded from it, through a virtual desktop. This page describes how to transfer files in both directions, and how to copy and paste text and images between the local and the remote computer.

## Uploading files

Files dragged from the local computer onto the virtual desktop are uploaded to the **Downloads** folder in the home folder on the remote computer. Dragging isn't supported yet in the app on Linux with Wayland.

To upload to another folder, move the pointer to the top edge of the window and choose **Files** in the toolbar. The Files window shows the folders of the remote computer. Open the folder, and then choose **Upload** or drag the files into it:

![The Documents folder of the remote computer in the Files window. Upload adds files to this folder, and choosing a file downloads it.](../../../assets/files.webp)

An upload never replaces an existing file. If the name is already taken, the new file gets a number, such as `Flight data (2).csv`.

Folders can't be uploaded directly. Compress a folder to a zip file first.

## Downloading files

Choose **Files** in the toolbar, open the folder, and choose a file to download it to the local computer.

Transfers continue when the Files window is closed, but the window of the virtual desktop has to stay open until they finish. If the connection is lost, the transfer starts again after reconnecting.

## Copy and paste

Text and images copied on the local computer can be pasted into programs in the virtual desktop, and the other way round. Formatting such as bold text and links is kept. Images can be up to 32 MB. Files can't be copied and pasted.

:::tip
In a browser, paste with <kbd>Ctrl</kbd> <kbd>V</kbd>, or <kbd>Command</kbd> <kbd>V</kbd> on a Mac. The **Paste** command in a program's menu may insert something that was copied earlier.
:::

## Shared virtual desktops

In a [shared virtual desktop](/fae/collaboration/sharing/), only the owner can upload, download, and copy and paste between the two computers. On a shared server, an administrator can [allow this for others](/fae/administration/security/policies/) or forbid it for everyone.

:::caution
People with control of a virtual desktop can use its programs to open and delete the owner's files on the remote computer.
:::
