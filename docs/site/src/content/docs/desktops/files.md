---
title: Files and clipboard
description: Upload and download files, and copy and paste between the local and the remote computer.
---

Virtual desktops can transfer files and share the clipboard between the local and the remote computer. This page describes how to upload and download files, and how to copy and paste text and images.

## Uploading files

The quickest way to upload a file or a folder is to drag and drop it onto the virtual desktop. It is saved on the remote computer, in the **Downloads** folder.

To save it somewhere else, open the toolbar at the top edge of the window and choose **Files**. This opens a window with the folders of the remote computer. Once the right folder is open, drag and drop the files into it, or choose **Upload** to pick files or a folder:

![The Documents folder of the remote computer in the Files window. Upload adds files to this folder, and choosing a file downloads it.](../../../assets/files.webp)

Uploads never overwrite anything. If the folder already contains `Flight data.csv`, for example, the new file is saved next to it as `Flight data (2).csv`.

## Downloading files

Downloads start from the same window. Choose **Files** in the toolbar, find the file, and click it to save it on the local computer. The bottom of the window shows how much has arrived, and the **x** next to it cancels the download:

![The file Wind tunnel.mp4 is downloading, with a progress bar and buttons to pause and to cancel.](../../../assets/download.webp)

To pause a transfer, choose **Pause** next to its progress. **Resume** continues it from the same point. This works for uploads as well as downloads.

Large files can take a while, and there is no need to wait for them. The Files window can be closed while a transfer is running, as long as the virtual desktop itself stays open. If the connection drops, the transfer continues as soon as it is back.

## Copy and paste

Fae manages copy and paste between your computer and the virtual desktop. If you copy something on your computer, it's available on the virtual desktop. The same is true the other way around.

This works for text, including its formatting and links, and for images up to 32 MB. Files have to be uploaded or downloaded instead.

:::tip
In a browser, paste with <kbd>Ctrl</kbd> <kbd>V</kbd>, or <kbd>Command</kbd> <kbd>V</kbd> on a Mac. Choosing **Paste** from a program's menu can insert something that was copied earlier.
:::

## Clipboard history

Fae keeps a history of what was copied in a virtual desktop or pasted into it. All virtual desktops on the same server share it, so something copied in one can be pasted into another.

Press <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>V</kbd>, or <kbd>Ctrl</kbd> <kbd>Command</kbd> <kbd>V</kbd> on a Mac, to open it. **Clipboard** in the toolbar does the same. Each card shows what was copied, in which virtual desktop, and when:

![The clipboard history at the bottom of the window, with cards for a paragraph, a command, a table, a link and a picture.](../../../assets/clipboard.webp)

Click a card to paste it into the program in front. To find an older one, start typing.

Right-click a card to edit or delete it, or to put it into a group. Groups are for things that are needed again and again, such as commands or addresses. They appear at the top of the history, and **+** adds a new one. Cards in a group stay until they are deleted. All others disappear after 30 days, or sooner once there are 1,000 cards or they take up 512 MB.

Passwords copied from a password manager are left out if the password manager marks them as secret.

### Settings

Open **Settings** in the toolbar and choose **Clipboard** to turn the history off, clear it, or change how long cards are kept. In a browser, choose **Change** next to **Clipboard history**:

![The clipboard settings in the Fae app. The menu Unlock with is open, and Your sign-in is selected.](../../../assets/clipboard-settings.webp)

The history is stored on the server, where it is available from every device. It can also be stored on the local computer instead. Switching between the two doesn't move the cards that are already there.

On the server, the history is always encrypted. **Unlock with** decides who has the key:

- **Your sign-in** keeps the key on the server. The history opens after signing in, and it is still there after a password or certificate has been replaced. The administrator of the server could open it too.
- **Your certificate** keeps the key away from the server, so the administrator can't open the stored history. Nobody can recover it if the certificate is lost. Without a suitable certificate, this option is called **Your devices**, and the key stays on the devices that are allowed to open the history.

This can only be changed in the Fae app, not in a browser.

### Allowing another device

With **Your certificate** or **Your devices**, a new device or browser shows a code instead of the history. To allow it, open the clipboard settings on a device that already shows the history, compare the code, and choose **Allow**.

## Shared virtual desktops

In a [shared virtual desktop](/fae/collaboration/sharing/), only the owner can transfer files or copy and paste between the computers, unless the administrator of a shared server [allows it for others](/fae/administration/security/policies/). An administrator can also turn these features off for everyone, including owners. Everyone has their own clipboard history, and only the owner can store it on the server.
