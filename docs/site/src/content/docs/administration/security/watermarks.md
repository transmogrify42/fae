---
title: Watermarks
description: Put people's names over the picture, or hide a pattern in it that shows where a leaked picture came from.
---

A watermark marks the picture of a virtual desktop with the person who is looking at it. It is for virtual desktops with confidential work. You can keep people from copying
files, but not from taking a photo of their screen. A watermark makes them think twice, or lets you find out later whose screen a leaked picture shows.

There are two kinds, a name that everyone sees and a hidden pattern, and you can use both. They are off until a
[policy](/fae/administration/security/policies/) turns them on. In many places, you have to tell people about them.

## Visible watermarks

Everyone but the owner sees their own name, the name of the computer and the date all over the virtual desktop:

```cedar
forbid (principal, action == Fae::Action::"skipWatermark", resource)
when { context.role != "owner" };
```

It is part of the video that Fae sends, so nobody can turn it off on their side.

## Hidden watermarks

This changes the picture so little that nobody notices. The pattern is different for each connection:

```cedar
forbid (principal, action == Fae::Action::"skipHiddenWatermark", resource)
when { context.role != "owner" };
```

If a screenshot turns up somewhere, ask Fae whose it was:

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
- Fae has to make a video of its own for each of these people. That takes about one CPU core for each while much of the picture moves.
- Strong compression can destroy the hidden pattern. If Fae finds none, that proves nothing.
- Fae finds the person in the audit log. On a shared server, only root can change that. In their own Fae, owners can change theirs.
