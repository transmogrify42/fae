---
title: Recording settings
description: Decide who may record virtual desktops, where recordings are kept, and for how long.
---

These settings are for administrators of a shared server. They decide where people's [recordings of their virtual desktops](/fae/desktops/recordings/) are saved, how long they stay,
and who may make and watch them. Without any settings, people decide this themselves. You may want to change that because recordings take up space, and
can show things that your organization doesn't want to keep.

## Storage and retention

This file decides where recordings are saved and how long they stay:

```toml title="/etc/fae/recordings.toml"
# All of these are optional.
folder = "/recordings"  # instead of people's homes
days = 30               # how long recordings are kept
remember-hours = 168    # how far back time travel can go. Without this, as far as people want
read-text = false       # don't read the text on the screen for the search
```

Fae deletes what is older within an hour while its owner has a virtual desktop open, and otherwise when they start the next one.

## Permissions

By default, only the owner of a virtual desktop can do either. [Policies](/fae/administration/security/policies/) decide it, with the actions `record` and
`watchRecordings`. This one turns recording and time travel off for everyone:

```cedar
forbid (principal, action == Fae::Action::"record", resource);
```

If you let other people watch, they can see the recordings of the virtual desktop that is running now, but none from before. Deleting a recording needs both
actions.
