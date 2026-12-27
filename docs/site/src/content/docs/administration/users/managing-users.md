---
title: Managing users
description: Add people, block them, sign them out, and decide which Linux account they use.
---

Add people who can sign in to Fae, block them, sign them out everywhere, and choose which Linux account they use on a shared server.

You have to add people only if they sign in with a password or an SSH key. With OAuth, PKI, SAML and Kerberos, everyone whom your provider or organization knows can
[sign in](/fae/administration/server/setup/#sign-in-methods) without any work from you.

The commands here are for your own virtual desktops. On a shared server, put `sudo` in front, or use **Users** in the
[admin console](/fae/administration/server/admin-console/). They then count for everyone there.

## New users

To let someone sign in to your own Fae with a password or an SSH key, add them:

```sh
fae user add andy                      # asks for a password
fae user add ben --ssh-key ben.pub
fae user list
fae user remove andy
```

You can also do this under **Users** in the [admin console](/fae/administration/server/admin-console/):

![The users Andy, Eva and Zoe, how each of them signs in, and what they can open.](../../../../assets/users.webp)

New users can't open anything yet. [Share a virtual desktop](/fae/collaboration/sharing/#sharing-with-people-who-sign-in) with them.

On a shared server, people who sign in with a password are the accounts of the server, so you add them there, for example with `useradd`.

## Blocked users

Keep someone out and end their connections at once, for example if they still have an account at your provider but shouldn't get in any more:

```sh
fae block andy@example.com
fae unblock andy@example.com
```

It ends only the connections. On a shared server, their virtual desktops keep running. This ends those and everything else that runs in the account:

```sh
sudo loginctl terminate-user andy
```

## Signing out

If someone loses a computer, sign them out everywhere:

```sh
fae user sign-out zoe
```

Otherwise, people stay signed in for this long:

| Signed in with | Your own virtual desktops | Shared server |
| --- | --- | --- |
| A password | 30 days after the last connection | 24 hours without use, and 7 days in any case |
| An SSH key | 30 days after the last connection | |
| OAuth, PKI, SAML or Kerberos | 24 hours | 24 hours |

A browser forgets people when they close the tab. When a password changes, people have to sign in again. On a shared server, that doesn't work for accounts from
a directory, so sign them out yourself.

## Aliases

If someone signs in in more than one way, join their names, so that you don't have to allow each one. Here, Andy uses OAuth on a laptop, and a certificate at a
workstation:

```sh
fae alias add andy andy@example.com "CN=Andy,O=Example"
```

Whatever you allow `andy` now counts for both.

## One-time links

Let someone connect from a computer that doesn't have their key or certificate, by making a one-time link for them:

```sh
fae url 32 --for andy
```

Whoever opens it can do everything that Andy may do, so send it to nobody else. It works once, for this virtual desktop. On a shared server,
only administrators can make such a link.

## Linux accounts

Everyone on a shared server needs a Linux account with their own name there. Zoe's virtual desktops run in the account `zoe`. Without such an account, nobody can start a virtual desktop.
System accounts, with a user ID below 1000, don't work.

To save you the work, accounts can be created automatically when someone first signs in with OAuth, PKI, SAML or Kerberos, or through a gateway:

```toml title="/etc/fae/accounts.toml"
create = true
```

These accounts have no password. Their user IDs come from the names, so someone has the same one on every server. That matters if several servers share
their home folders.

To let several people use one account, write rules into the settings of the way in which they sign in, such as `openid.toml`. The first rule that fits counts, and nobody else
can sign in:

```toml
[[accounts]]
person = "zoe"
account = "admin"

[[accounts]]
group = "engineers"
account = "ec2-user"
```

They have separate virtual desktops, and the audit log has their own names. But they share the files of the account, and can reach each other's programs.

## Users file

Instead of using the commands, you can edit `~/.config/fae/people.toml`, or `/etc/fae/people.toml` on a shared server. Changes apply at once.
