---
title: Chat rooms for teams
description: Give teams chat rooms that stay when desktops end.
sidebar:
  order: 10
---

The chat in a desktop ends with the desktop. Rooms stay. Write them on the computer where people sign in, which is the gateway if
you have one:

```toml title="/etc/fae/rooms.toml"
[[rooms]]
name = "Everyone"

[[rooms]]
name = "Animation"
groups = ["animators"]
people = ["ana"]
```

- A room without `groups` and `people` is for everyone who can sign in. Groups come from the system and from your sign-in provider.
- People find their rooms in the chat of any desktop.
- A room keeps its last 500 messages in `/var/lib/fae/rooms`. They aren't encrypted there, so administrators can read them.
- Changes apply within five minutes, or when someone opens a desktop.
