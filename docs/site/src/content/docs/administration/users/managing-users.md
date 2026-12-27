---
title: Managing users
description: Add people, block them, sign them out, and decide which Linux account they use.
---

This page is about the people who can sign in to Fae: how you add someone, block them, sign them out everywhere, and choose which Linux account they
use on a shared server.

Whether you have to add people at all depends on [how they sign in](/fae/administration/server/setup/#sign-in-methods). With OAuth, PKI, SAML and
Kerberos, your provider or your organization already knows them, and they can sign in without any work from you. With a password or an SSH key, you add
them first.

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

They can't open anything yet. [Share a virtual desktop](/fae/collaboration/sharing/#users-and-groups) with them.

On a shared server, people who sign in with a password are the accounts of the server, so you add them there, for example with `useradd`.

## Blocked users

Blocking keeps someone out and ends their connections at once, whatever else lets them in. Use it when someone shouldn't get in any more, but still has
an account at your provider:

```sh
fae block andy@example.com
fae unblock andy@example.com
```

It ends only the connections. On a shared server, their virtual desktops keep running. This ends those and everything else that runs in the account:

```sh
sudo loginctl terminate-user andy
```

## Signing out

Fae recognizes a computer for a while, so that people don't have to sign in every time. If a computer is lost, sign its owner out everywhere:

```sh
fae user sign-out zoe
```

Without that, it ends by itself:

| Signed in with | Your own virtual desktops | Shared server |
| --- | --- | --- |
| A password | 30 days after the last connection | 24 hours without use, and 7 days in any case |
| An SSH key | 30 days after the last connection | |
| OAuth, PKI, SAML or Kerberos | 24 hours | 24 hours |

A browser forgets people when they close the tab. When a password changes, people have to sign in again. On a shared server, that doesn't work for accounts from
a directory, so sign them out yourself.

## Aliases

Suppose Andy uses OAuth on a laptop, and a certificate at a workstation. To Fae, these are two people, because it can't know that they are the same. Tell it
with an alias:

```sh
fae alias add andy andy@example.com "CN=Andy,O=Example"
```

Whatever you allow `andy` now counts for both.

## One-time links

If Andy is at a computer without their key or certificate, make a one-time link that says that it is them:

```sh
fae url 32 --for andy
```

Whoever opens it is Andy to Fae, with everything that Andy may do, so send it to nobody else. It works once, for this virtual desktop. On a shared server,
only administrators can make such a link.

## Linux accounts

On a shared server, virtual desktops run in Linux accounts. Everyone gets the one with their own name, so Zoe's virtual desktops run in the account `zoe`. If there is no such
account, Fae tells them to ask you. System accounts, with a user ID below 1000, are never used.

If you don't want to create the accounts yourself, Fae can do it when someone first signs in with OAuth, PKI, SAML or Kerberos, or through a
gateway:

```toml title="/etc/fae/accounts.toml"
create = true
```

These accounts have no password. Their user IDs come from the names, so someone has the same one on every server. That matters if several servers share
their home folders.

Several people can also use one account. Then write rules into the settings of the way in which they sign in, such as `openid.toml`. The first rule that fits counts, and
nobody else can sign in:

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

Everything that you change on this page is saved in a file. The commands write to `~/.config/fae/people.toml`, or to `/etc/fae/people.toml` on a shared server. You can also edit the file. Changes apply at once.
