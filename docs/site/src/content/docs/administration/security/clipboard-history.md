---
title: Clipboard history
description: Decide who can open the clipboard history that Fae stores on a server.
---

Fae keeps a [history of what people copy](/fae/desktops/files/#copy-and-paste), and normally stores it on the server. It can contain confidential text and images, so it is always encrypted there. This page describes who can open it, and how to restrict that.

## Choosing who holds the key

The owner of a history decides who holds its key. In the Fae app, the choice is in the toolbar under **Settings**, **Clipboard**, **Unlock history with**:

![The clipboard settings in the Fae app. The menu Unlock history with is open, and Your sign-in is selected.](../../../../assets/clipboard-settings.webp)

With **Your sign-in**, which is selected at first, the server holds the key. The history opens on every device after signing in, and it isn't lost when a password or certificate is replaced. However, an administrator of the server can open it too, because the key is stored next to it.

With **Your certificate**, only the owner's certificate can open the history. An administrator can't read what is stored, but can't recover it either if the certificate is lost. On computers without a suitable certificate, the choice is called **Your devices**, and each device has its own key instead.

Neither choice hides what is being copied at the moment. The virtual desktop runs on the server, so an administrator who controls the server could still watch the clipboard while it is in use.

## Allowing a new device

If the server doesn't hold the key, a new device can't open the history by itself. It shows a code instead. To allow the device, open the clipboard settings on one that already shows the history, check that both show the same code, and choose **Allow**.

## Restricting it for everyone

On a shared server, an administrator can use a policy to turn the history off, or to require that the server doesn't hold the key. [Policies](/fae/administration/security/policies/#limiting-the-clipboard-history) has an example of both.
