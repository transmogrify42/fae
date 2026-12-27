---
title: Watermarks
description: Put people's names over the picture, or hide a pattern in it that shows where a leaked picture came from.
---

Mark the picture of a virtual desktop with the person who is looking at it, if the work in it is confidential. You can't keep people from taking a photo of their screen, but a
watermark makes them think twice, or lets you find out later whose screen a leaked picture shows.

There are two kinds, a name that everyone sees and a hidden pattern, and you can use both. They are off until a
[policy](/fae/administration/security/policies/) turns them on. In many places, you have to tell people about them.

## Visible watermarks

Show everyone but the owner their own name, the name of the computer and the date all over the virtual desktop:

```cedar
forbid (principal, action == Fae::Action::"skipWatermark", resource)
when { context.role != "owner" };
```

Nobody can turn it off on their side.

![A spreadsheet in a virtual desktop, with Ana's name and the date all over it.](../../../../assets/watermark.webp)

## Hidden watermarks

Hide a pattern in the picture that is different for each connection. Nobody notices it:

```cedar
forbid (principal, action == Fae::Action::"skipHiddenWatermark", resource)
when { context.role != "owner" };
```

If a screenshot turns up somewhere, find out whose it was:

```sh
sudo fae watermark screenshot.png --log /var/log/fae/audit.jsonl
```

For a photo of a screen, also give the size of the virtual desktop, and where its four corners are in the photo:

```sh
sudo fae watermark photo.jpg --screen 1920x1080 --corners 81,34 1667,2 1633,1044 32,1008 \
  --log /var/log/fae/audit.jsonl
```

## Limitations

- People with a watermark can't watch recordings, because recordings have none.
- Each person with a watermark takes about one CPU core on the server while much of the picture moves.
- Strong compression can destroy the hidden pattern. So if none is found, that proves nothing.
- The name comes from the audit log. On a shared server, only root can change that. For their own virtual desktops, owners can change it.
