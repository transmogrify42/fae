---
title: Files and clipboard
description: Upload and download files, and copy and paste between the local and the remote computer.
---

Virtual desktops can transfer files and share the clipboard between the local and the remote computer. This page describes how to upload and download files, and how to copy and paste text and images.

## Uploading files

The quickest way to upload a file or a folder is to drag and drop it onto the virtual desktop. It is saved on the remote computer, in the **Downloads** folder.

To save it somewhere else, open the toolbar at the top edge of the window and choose **Files**. This opens a window with the folders of the remote computer. Once the right folder is open, drag and drop the files into it, or choose **Upload** to pick them from a list:

![The Documents folder of the remote computer in the Files window. Upload adds files to this folder, and choosing a file downloads it.](../../../assets/files.webp)

Uploads never overwrite anything. If the folder already contains `Flight data.csv`, for example, the new file is saved next to it as `Flight data (2).csv`.

:::note
Drag and drop doesn't work yet in the Fae app on Linux desktops that use Wayland. Choose **Upload** in the Files window instead, or open the virtual desktop in a browser.
:::

## Downloading files

Downloads start from the same window. Choose **Files** in the toolbar, find the file, and click it to save it on the local computer. The bottom of the window shows how much has arrived, and the **x** next to it cancels the download:

![The file Wind tunnel.mp4 is downloading, with a progress bar and a button to cancel.](../../../assets/download.webp)

To pause a transfer, choose **Pause** next to its progress. **Resume** continues it from the same point. This works for uploads as well as downloads.

Large files can take a while, and there is no need to wait for them. The Files window can be closed while a transfer is running, as long as the virtual desktop itself stays open. If the connection drops, the transfer starts over as soon as it is back.

## Copy and paste

Fae manages copy and paste between your computer and the virtual desktop. If you copy something on your computer, it's available on the virtual desktop. The same is true the other way around.

This works for text, including its formatting and links, and for images up to 32 MB. Files have to be uploaded or downloaded instead.

:::tip
In a browser, paste with <kbd>Ctrl</kbd> <kbd>V</kbd>, or <kbd>Command</kbd> <kbd>V</kbd> on a Mac. Choosing **Paste** from a program's menu can insert something that was copied earlier.
:::

## Shared virtual desktops

In a [shared virtual desktop](/fae/collaboration/sharing/), only the owner can transfer files or copy and paste between the computers, unless the administrator of a shared server [allows it for others](/fae/administration/security/policies/). An administrator can also turn these features off for everyone, including owners.

:::caution
This doesn't protect the owner's files from people who have control of the virtual desktop. They can open and delete them with its programs, just as the owner can.
:::
