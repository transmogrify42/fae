---
title: Watermarks
description: Show people's names on the screen, or hide a pattern that tells you where a leaked picture came from.
---

You can stop people from copying files, but not from taking a photo of their screen. With a watermark, such a photo shows who took it. If people know this, they are more careful with confidential work.

There are two kinds. You turn on one or both with a [policy](/fae/administration/security/policies/):

- **Visible watermarks** show the person's name on the screen.
- **Hidden watermarks** can't be seen, but you can find them in a leaked picture later.

Depending on the country, you may have to tell people that you use hidden watermarks.

## Visible watermarks

This shows a watermark to everyone except the owner of the virtual desktop:

```cedar title="/etc/fae/policy.cedar"
forbid (principal, action == Fae::Action::"skipWatermark", resource)
when { context.role != "owner" };
```

People see their own name, the name of the server and the date. They can't turn it off:

![Ana's name, the name of the server and the date all over a spreadsheet.](../../../../assets/watermark-close.webp)

## Hidden watermarks

This hides a pattern in the picture that is different for each connection:

```cedar title="/etc/fae/policy.cedar"
forbid (principal, action == Fae::Action::"skipHiddenWatermark", resource)
when { context.role != "owner" };
```

If you find a screenshot somewhere, this command compares its pattern with the audit log, and shows you who was connected:

```sh
sudo fae watermark screenshot.png --log /var/log/fae/audit.jsonl
```

For a photo of a screen, also enter the size of the virtual desktop, and the positions of its four corners in the photo:

```sh
sudo fae watermark photo.jpg --screen 1920x1080 --corners 81,34 1667,2 1633,1044 32,1008 \
  --log /var/log/fae/audit.jsonl
```

If you find nothing, the picture can still come from your server, because strong compression can destroy the pattern.

## Before you turn them on

- Each person with a watermark needs about one processor core on the server while much of the picture moves.
- People with a watermark can't watch recordings, because recordings don't have any.
- A hidden watermark is only as reliable as the audit log. On a shared server, only administrators can change the log. In their own virtual desktops, owners can change it too.
