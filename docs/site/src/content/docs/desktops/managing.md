---
title: Managing virtual desktops
sidebar:
  label: Managing desktops
description: Manage the lifecycle of virtual desktops, discover which ones are running, and secure them.
---

Virtual desktops are managed by the `fae` CLI or admin GUI. This page describes how to manage their lifecycle, discover what virtual desktops are running, and secure them.

## Lifecycle

### Starting

`fae start` creates a virtual desktop. The name after the colon is optional:

```sh
fae start :work
```

A virtual desktop without a name is identified by its number, such as 32. The number works in place of the name in every command.

### Opening

A virtual desktop is opened by name. From another computer, the name of the host comes first:

```sh
fae :work          # on the same computer
fae server:work    # from another computer
```

The Fae app accepts the same address:

![The address field in the Fae app. The address server:work opens a virtual desktop, and server shows the list.](../../../assets/address.webp)

### Stopping

Closing the window disconnects from the virtual desktop and leaves it running. Logging out from its menu stops it, as does `fae stop`:

```sh
fae stop work
```

Stopping a virtual desktop closes its programs, and unsaved work is lost. Restarting the host stops all of its virtual desktops. On a shared server, administrators can also end virtual desktops in the [admin console](/fae/administration/server/admin-console/), or have [unused ones](/fae/administration/server/setup/#unused-virtual-desktops) suspended and ended after some time.

## Listing virtual desktops

`fae list` shows the virtual desktops that are running on the current computer.

For another computer, the list is available in the Fae app at the address `server`, and in a browser at `https://server:8443`. It opens running virtual desktops and starts new ones:

![The list of virtual desktops, with work, simulation and New desktop.](../../../assets/list.webp)

The list appears when at least two virtual desktops are running. A single one opens directly, and if there are none, a new one starts.

## Security

### Passwords

A password adds a second check after sign-in. It applies to everyone who opens the virtual desktop, including its owner:

```sh
fae password work            # set or change the password
fae password work --remove   # remove it
```

### One-time links

A one-time link opens a virtual desktop on a computer without the owner's SSH key or certificate:

```sh
fae url work             # opens in the Fae app
fae url work --browser   # opens in a browser
```

The link expires after a day and works once. The computer that used it can open the same virtual desktop again later, but no others.

:::caution
A one-time link gives full access as the owner. To give other people access, [share the virtual desktop](/fae/collaboration/sharing/) instead.
:::

## Primary screen

Fae can also share the primary screen of a computer, with the programs that are already open on it.

On Linux, the primary screen is number 0:

```sh
fae start :0     # on the computer being shared
fae server:0     # from another computer
```

On Windows and macOS, the primary screen is opened with a link:

```sh
fae start
fae url
```

macOS and some Linux desktops, such as KDE, ask for permission on the primary screen the first time.

The monitor of the shared computer behaves differently on each system:

| System | Monitor while connected | Requirement |
| --- | --- | --- |
| Linux with X11 | Dark, and locked after disconnecting | None |
| Linux with Wayland | Shows all activity | The computer must be unlocked |
| Windows and macOS | Shows all activity | The computer must be unlocked |
