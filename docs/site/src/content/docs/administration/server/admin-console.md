---
title: Admin console
description: See what happens on your servers, and manage virtual desktops, users and sign-in in a browser.
---

The admin console is a web page where you see everything that runs on a shared server, and can act on it. If the server is slow, you find out who is using it. Before a restart, you can tell everyone to save their work.

![A list of servers with their CPU and memory use, the number of virtual desktops, and a switch for new ones.](../../../../assets/console-servers.webp)

If you have several servers behind a [gateway](/fae/administration/clusters/gateway/), you manage all of them on this page.

## Administrators

On a shared server, nobody can open the console until you decide who the administrators are. You do this with a [policy](/fae/administration/security/policies/). First, copy the default policies into a file, because your own file replaces them:

```sh
fae policy default | sudo tee /etc/fae/policy.cedar
```

Then add this at the end of the file:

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

The three actions stand for:

| Action | What it allows |
| --- | --- |
| `observe` | Seeing servers, virtual desktops and usage |
| `manage` | Ending virtual desktops, signing people out, sending messages and turning servers off |
| `administer` | Changing users, groups and authentication |

You can use a group from Linux, from your sign-in provider, or [from Fae](/fae/administration/users/groups/). If you have a gateway, only the policies on the gateway count.

Now open the address of your server with `/console` at the end, such as `https://server/console`, and sign in.

## Everyday tasks

- **Find out why a server is slow:** under **Servers**, you see how busy each one is. Under **Desktops**, you see who uses it.
- **End a virtual desktop:** choose **Desktops**, and end the one that is stuck. Its programs end too, and unsaved work is lost.
- **Tell people something:** choose **Message everyone**, or **Message** next to one server. The text appears on their virtual desktops.
- **Prepare a server for an update:** turn off **New desktops** for it. Virtual desktops that are open keep running, but new ones start on other servers.
- **Plan for more servers:** under **Usage**, you see how much virtual desktops were used in the past weeks, and how good the connections were.
- **Let people in or keep them out:** choose [**Users**](/fae/administration/users/managing-users/), and choose **Authentication** to set up [OAuth](/fae/administration/users/authentication/oauth/) or [PKI](/fae/administration/users/authentication/pki/).

You can't see what is on someone's virtual desktop in the console.

## Your own virtual desktops

If you use Fae only for yourself, you have a console too, at `https://server:8443/console`. You can manage the people whom you share with there. You don't need a policy, because you are the administrator.

## Usage history

The numbers under **Usage** are kept for 90 days. To change this, write the number of days into this file:

```toml title="/etc/fae/history.toml"
days = 30   # 0 turns the history off
```
