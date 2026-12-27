---
title: Admin console
description: See what happens on your servers, and manage virtual desktops, users and sign-in in a browser.
---

See what is happening on a shared server right now, and step in: end a virtual desktop that is stuck, warn everyone before a restart, or block someone. The admin console is a
web page for administrators. If you have several servers behind a [gateway](/fae/administration/clusters/gateway/),
it shows all of them together.

You find it at the address where people sign in, with `/console` at the end, such as `https://server/console`.

![The console with six servers, their load, and how many virtual desktops each one has.](../../../../assets/console.webp)

There you can:

- see all servers and virtual desktops, who uses them, and how busy they are
- end virtual desktops, and sign people out
- show a message on all virtual desktops, for example before a restart
- keep new virtual desktops away from a server that you want to update
- see how much virtual desktops were used in the past weeks, and how good the connections were

**Users** is for [people](/fae/administration/users/managing-users/) and [groups](/fae/administration/users/groups/), and **Authentication** for
[OAuth](/fae/administration/users/authentication/oauth/) and [PKI](/fae/administration/users/authentication/pki/).

The console never shows what is on someone's virtual desktop.

## Administrators

Choose who can open the console with a policy. Until then, nobody can, not even you. Start from the default policies, because your file replaces them:

```sh
fae policy default | sudo tee /etc/fae/policy.cedar
```

Then add who the administrators are:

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

`observe` is for looking, `manage` for everything that changes virtual desktops and servers, and `administer` for users and sign-in. The groups are
[Fae's own](/fae/administration/users/groups/), those of Linux on the server, or those of your sign-in provider.

With a gateway, its policies alone decide this.

## Your own virtual desktops

Without a shared server, open `https://server:8443/console` to manage your own virtual desktops. You need no policy for that.

## Usage history

Choose how many days of use and load the console keeps. Without this, it is 90:

```toml title="/etc/fae/history.toml"
days = 30   # 0 turns the history off
```
