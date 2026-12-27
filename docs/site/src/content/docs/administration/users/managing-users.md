---
title: Managing users
description: Add people, keep them out, sign them out, and choose their Linux accounts.
---

A user is anyone who can sign in to your Fae. How people become users depends on how they sign in:

- **With a password or an SSH key:** you add each person yourself.
- **With OAuth, PKI, SAML or Kerberos:** you don't have to add anyone. Everyone who has an account at your provider, or a valid certificate, can [sign in](/fae/administration/server/setup/#sign-in-methods).

Signing in doesn't let anyone into your virtual desktops yet. For that, you [share them](/fae/collaboration/sharing/#sharing-with-people-who-sign-in).

You can manage users with commands on the server, or under **Users** in the [admin console](/fae/administration/server/admin-console/):

![Andy and Eva, how they sign in, their group, and the buttons Change and Block.](../../../../assets/users-list.webp)

On a shared server, put `sudo` in front of the commands on this page. They then apply to everyone on the server.

## Adding users

This adds Andy with a password, and Ben with a public SSH key:

```sh
fae user add andy                      # asks for a password
fae user add ben --ssh-key ben.pub
```

To see everyone, or to remove someone:

```sh
fae user list
fae user remove andy
```

On a shared server, passwords belong to the Linux accounts of the server. Instead of using `fae user add`, create an account there, for example with `useradd`.

## Blocking users

Block someone who shouldn't get in any more, but still has an account at your provider. They are disconnected at once, and can't sign in again until you unblock them:

```sh
fae block andy@example.com
fae unblock andy@example.com
```

On a shared server, their own virtual desktops keep running. To end those and all other programs of the account, run:

```sh
sudo loginctl terminate-user andy
```

## Signing people out

People don't have to sign in each time they connect. If someone loses a computer, sign them out, so that nobody can use it to connect:

```sh
fae user sign-out zoe
```

Without this, they stay signed in for some time:

| Signed in with | Your own virtual desktops | Shared server |
| --- | --- | --- |
| Password | 30 days after the last connection | 24 hours after the last use, and 7 days at most |
| SSH key | 30 days after the last connection | |
| OAuth, PKI, SAML or Kerberos | 24 hours | 24 hours |

In a browser, people are signed out when they close the tab. After a change of their password, they have to sign in again everywhere. The exception is a shared server with accounts from a directory, such as LDAP. Sign people out yourself after a change there.

## People with several accounts

Someone may sign in in more than one way, for example with OAuth on a laptop and with a certificate at a workstation. Give both accounts one name:

```sh
fae alias add andy andy@example.com "CN=Andy,O=Example"
```

When you now share something with `andy`, it works with both.

## Links for others

If someone has to connect from a computer without their key or certificate, you can make a one-time link for them:

```sh
fae url work --for andy
```

Send it only to Andy, because whoever opens the link can do everything that Andy can do in this virtual desktop. On a shared server, only administrators can make a link for someone else.

## Linux accounts

On a shared server, the programs and files of each person belong to a Linux account with the same name. Zoe's virtual desktops run in the account `zoe`. Someone who has no account on the server can sign in, but can't start a virtual desktop. System accounts, with a user ID below 1000, don't work.

You can have these accounts created when people sign in for the first time with OAuth, PKI, SAML, Kerberos or through a gateway:

```toml title="/etc/fae/accounts.toml"
create = true
```

The new accounts have no password. Someone gets the same user ID on every server, so that home folders on shared storage work.

### Sharing one account

Several people can also use the same Linux account, for example `ec2-user` on a cloud server. Add rules to the settings file of the sign-in method, such as `/etc/fae/openid.toml`:

```toml
[[accounts]]
person = "zoe"
account = "admin"

[[accounts]]
group = "engineers"
account = "ec2-user"
```

The first rule that matches is used. People for whom there is no rule can't sign in any more.

Each person has their own virtual desktops, and their own name in the audit log. But they share all files of the account, and can also reach each other's programs.

## Users file

All of this is saved in `~/.config/fae/people.toml`, or in `/etc/fae/people.toml` on a shared server. You can also edit the file, and changes apply at once.
