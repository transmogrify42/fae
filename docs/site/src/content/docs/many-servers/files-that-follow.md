---
title: Files that follow people
description: Copy home folders between servers through shared storage.
sidebar:
  order: 2
---

If homes are on shared storage, people already have their files on every server, and you don't need this. Otherwise, homes can be
copied through a shared folder:

```toml title="/etc/fae/profiles.toml on each server"
folder = "/srv/profiles"  # shared storage that all servers mount, such as NFS

# Optional. These are the defaults.
leave-out = [".cache", ".local/share/Trash", ".local/share/containers", ".Xauthority"]
versions = 30
```

- Before someone's first desktop on a server starts, new files are copied to their home. After their last desktop ends, changes are
  copied back. Nothing is copied in between.
- `leave-out` lists the paths that stay on their server. Your list replaces the default one.

People need the same user ID on all servers. Root creates a folder for each person in the shared one. If your NFS server
doesn't allow that, create the folders yourself. Each belongs to its person and has mode 700.

## If a file changed on two servers

The newer file stays. The older one is next to it, with the server's name, such as `plan (from server-1).odt`. In folders that start
with a dot, only the newest version stays.

## Go back to an older version

People can do this themselves:

```sh
fae profile versions
fae profile back 12
```

## If the shared folder can't be reached

People work with the files that are on the server, and a message says that the others are missing.
