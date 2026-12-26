---
title: Manage recordings
description: Choose where recordings are stored, for how long, and who can make them.
sidebar:
  order: 7
---

```toml title="/etc/fae/recordings.toml"
# All of these are optional.
folder = "/recordings"
days = 30               # how long recordings are kept
remember-hours = 168    # how far back time travel can go. Without this, as far as people want
read-text = false       # don't read the text on the screen for the search
```

Expired recordings are deleted within an hour while their owner has a desktop, and otherwise when the owner starts the next one.

By default, only a desktop's owner can record and watch. [This policy](/fae/servers/policies/#examples) lets people with control
record too. `watchRecordings` works the same way. Guests with that permission can watch the recordings of the desktop that is
running now, but not older ones. Deleting a recording needs both permissions.
