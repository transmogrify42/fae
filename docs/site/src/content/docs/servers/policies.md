---
title: Policies
description: Decide who may connect, control, copy, print, record and more.
sidebar:
  order: 3
---

Policies are written in [Cedar](https://www.cedarpolicy.com). There are two files:

| File | Who writes it |
| --- | --- |
| `/etc/fae/policy.cedar` | Administrators. It replaces the built-in policies |
| `~/.config/fae/policy.cedar` | The desktop's owner. It can only forbid more |

Changes apply within seconds, also to people who are connected.

## Start from the defaults

```sh
fae policy default | sudo tee /etc/fae/policy.cedar
```

By default, the owner can do everything. Guests can watch, listen, draw, chat, use the whiteboard and join calls. With control,
they can also use the mouse and keyboard. They can't copy, transfer files or print.

## Examples

Limit the number of desktops on a server. People read the message:

```cedar
@message("All desktops are taken. Try again later.")
forbid (principal, action == Fae::Action::"start", resource)
when { context.desktopsOnComputer >= 10 };
```

Keep large files and one folder on the server:

```cedar
forbid (principal, action == Fae::Action::"fileDownload", resource)
when {
  context.sizeBytes > 100000000 ||
  context has file && context.file.path like "/srv/secret/*"
};
```

Let everyone with control record:

```cedar
@id("participants-record")
permit (principal, action == Fae::Action::"record", resource)
when { context.role == "control" };
```

Turn off cameras in calls, but keep the voices:

```cedar
forbid (principal, action == Fae::Action::"showCamera", resource);
```

Keep AI agents away from the mouse and keyboard. For a single agent, write `principal == Fae::Agent::"Claude"`:

```cedar
forbid (principal is Fae::Agent, action == Fae::Action::"control", resource);
```

## Check and test

```sh
fae policy check my.cedar
fae policy test Zoe control --role control --address 10.1.2.3
fae policy test Zoe fileDownload --role owner --path /home/zoe/plan.pdf --bytes 5000
```

`fae policy test` says whether something is allowed, and which policy decides it. `fae policy schema` lists every action and
everything that a policy can depend on.
