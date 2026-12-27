---
title: Recording settings
description: Decide who can record on a shared server, and how long recordings are kept.
---

People can [record their virtual desktops](/fae/desktops/recordings/), and keep the recordings as long as they want. On a shared server, this can fill the disk, or keep things that your organization has to delete after some time. As an administrator, you can set limits for everyone.

## Storage

Write the limits into this file. You can leave out each of them:

```toml title="/etc/fae/recordings.toml"
# Save recordings here instead of in home folders
folder = "/recordings"

# Delete recordings after 30 days
days = 30

# With time travel, people can go back 168 hours, a week
remember-hours = 168

# Don't read the text on the screen. People can't search for it then
read-text = false
```

Old recordings are deleted within an hour if their owner has a virtual desktop open. Otherwise, they are deleted when the owner starts the next one.

## Permissions

With [policies](/fae/administration/security/policies/), you decide who can use the actions `record` and `watchRecordings`. By default, only the owner of a virtual desktop can do both. To turn off recording and time travel for everyone, use this policy:

```cedar title="/etc/fae/policy.cedar"
forbid (principal, action == Fae::Action::"record", resource);
```

If you allow other people to watch recordings, they can only see those of the virtual desktop that is running now, not older ones. To delete a recording, someone needs both actions.
