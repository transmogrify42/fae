---
title: The console
description: See all servers and desktops, and manage them, people and sign-in.
sidebar:
  order: 5
---

Open `https://server/console`, or `/console` at the gateway's address. Administrators can:

- end desktops and sign people out
- show a message on all desktops
- keep new desktops away from a server, for example before an update
- see how much desktops were used, how well connections worked and how busy the servers were

**Users** shows everyone who has signed in. There you can block people, sign them out, put them into groups, and say which
[identities are the same person](/fae/use/people/#one-person-with-several-identities). **Authentication** sets up OAuth and PKI, and
tests them. After you add PKI, run `sudo systemctl restart fae`, so that browsers offer the right certificates.

The console never shows what is on a desktop.

![The console with six servers, their load, and how many desktops each one has.](../../../assets/console.webp)

## Choose administrators

Nobody is an administrator until a policy permits it. [Start from the default policies](/fae/servers/policies/#start-from-the-defaults),
and add for example:

```cedar title="/etc/fae/policy.cedar"
// Members of this group can do everything in the console.
permit (
  principal in Fae::Group::"fae-admins",
  action in [Fae::Action::"observe", Fae::Action::"manage", Fae::Action::"administer"],
  resource
);

// Others can only look.
permit (principal in Fae::Group::"support", action == Fae::Action::"observe", resource);
```

`administer` is for **Users** and **Authentication**, `manage` for everything else that changes something.

With a gateway, only the gateway's policies decide this.

## History

Usage and load are kept for 90 days in `/var/lib/fae/history`. To change that:

```toml title="/etc/fae/history.toml"
days = 30   # 0 turns the history off
```
