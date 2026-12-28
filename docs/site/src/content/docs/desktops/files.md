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

Text keeps its formatting and links, and images can be up to 32 MB. Files aren't copied this way, so upload or download them instead.

In a browser, paste with <kbd>Ctrl</kbd> <kbd>V</kbd>, or <kbd>Command</kbd> <kbd>V</kbd> on a Mac. The browser hands over what was copied on the local computer only when these keys are pressed. Right-clicking in the virtual desktop and choosing **Paste** doesn't include it.

Copying something new normally replaces whatever was copied before. Fae keeps the earlier copies as well, in a clipboard history that opens with <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>V</kbd>, or <kbd>Ctrl</kbd> <kbd>Command</kbd> <kbd>V</kbd> on a Mac. **Clipboard** in the toolbar opens it too:

![The clipboard history at the bottom of the window, with cards for a paragraph, a command, a table, a link and a picture.](../../../assets/clipboard.webp)

Each card is something that was copied, with the newest first. Clicking a card pastes it into the program in front, and typing searches for an older one. All virtual desktops on the same server share the history, so a table copied in one can be pasted into another.

Cards disappear after 30 days, or earlier once there are 1,000 of them or they take up 512 MB. To keep something for longer, such as a command that is needed every week, right-click its card and put it into a group. Groups appear at the top of the history, where **+** adds a new one, and their cards stay until they are deleted. The same menu edits and deletes cards.

Passwords copied from a password manager stay out of the history, as long as the password manager marks them as secret.

### Clipboard settings

To turn the history off, clear it, or change how long cards are kept, open **Settings** in the toolbar and choose **Clipboard**. In a browser, choose **Change** next to **Clipboard history** instead:

![The clipboard settings in the Fae app. The menu Unlock with is open, and Your sign-in is selected.](../../../assets/clipboard-settings.webp)

The history is stored on the server, so the same cards are there from every device. If it shouldn't leave the local computer, it can be stored there instead. Existing cards stay where they are when this changes.

On the server, the history is encrypted, and **Unlock with** in the Fae app decides who holds the key. With **Your sign-in**, the server holds it. Signing in is enough to open the history, even after a password or certificate has been replaced, but the administrator of the server could open it as well.

**Your certificate** closes that gap by keeping the key away from the server. The administrator can't open the stored history, and in return nobody can recover it if the certificate is lost. Where there is no suitable certificate, the option is called **Your devices**, and each device holds the key itself.

With either of these, a new device first shows a code instead of the history. To let it in, open the clipboard settings on a device that already shows the history, check that the code is the same, and choose **Allow**.

## Shared virtual desktops

In a [shared virtual desktop](/fae/collaboration/sharing/), only the owner can transfer files or copy and paste between the computers, unless the administrator of a shared server [allows it for others](/fae/administration/security/policies/). An administrator can also turn these features off for everyone, including owners. Everyone has their own clipboard history, and only the owner can store it on the server.
