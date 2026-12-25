---
title: Watermarks
description: Show or hide names in the picture, and find out where a leaked picture came from.
sidebar:
  order: 8
---

Watermarks are off until a policy turns them on. In many places, you have to tell people about them.

## A visible watermark

This policy puts each person's name, the computer and the date over the picture, for everyone but the owner:

```cedar
forbid (principal, action == Fae::Action::"skipWatermark", resource)
when { context.role != "owner" };
```

The watermark is part of the video, so no client can turn it off.

## A hidden watermark

This one adds a faint pattern to the picture that people don't notice. It is different for each connection:

```cedar
forbid (principal, action == Fae::Action::"skipHiddenWatermark", resource)
when { context.role != "owner" };
```

If a screenshot or a photo of a desktop turns up, find out whose picture it was:

```sh
sudo fae watermark screenshot.png --log /var/log/fae/audit.jsonl
sudo fae watermark photo.jpg --screen 1920x1080 --corners 81,34 1667,2 1633,1044 32,1008 \
  --log /var/log/fae/audit.jsonl
```

A photo needs the size of the desktop, and the positions of its four corners in the photo.

## Limits

- People with either watermark can't watch recordings, because recordings have none.
- Each of these people needs their own video, which takes about one CPU core while much of the picture moves.
- Strong compression can destroy the hidden pattern. A picture without one proves nothing.
- Owners of unmanaged desktops can change their own audit log. There, the hidden watermark only traces guests without control.
