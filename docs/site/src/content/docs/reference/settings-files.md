---
title: Settings files
description: Every file that administrators can write, and where data is stored.
sidebar:
  order: 2
---

None of these files has to exist. Most changes apply right away. The linked pages say where that isn't so.

## Settings

| File | Purpose |
| --- | --- |
| `/etc/fae/service.env` | [Certificate](/fae/servers/certificates/) for the managed service |
| `/etc/fae/banner.md` | [Text before signing in](/fae/servers/setup/#the-sign-in-page) |
| `/etc/fae/page.toml` | [Look of the sign-in page](/fae/servers/setup/#the-sign-in-page) |
| `/etc/fae/policy.cedar` | [Policies](/fae/servers/policies/) |
| `/etc/fae/openid.toml` | [OAuth](/fae/sign-in/openid/) |
| `/etc/fae/saml.toml` | [SAML](/fae/sign-in/saml/) |
| `/etc/fae/certificates.toml` | [PKI: personal certificates and smart cards](/fae/sign-in/personal-certificates/) |
| `/etc/fae/kerberos.toml` | [Kerberos](/fae/sign-in/kerberos/) |
| `/etc/fae/accounts.toml` | [Automatic accounts](/fae/sign-in/overview/#create-accounts-automatically) |
| `/etc/fae/devices.toml` | [Managed computers](/fae/sign-in/managed-computers/) |
| `/etc/fae/servers.toml` | [Servers behind a gateway](/fae/many-servers/several-servers/), and [power](/fae/many-servers/power/) |
| `/etc/fae/gateways.toml` | Gateways that can sign people in on this server. Written by `fae service trust` |
| `/etc/fae/pools.toml` | [Kinds of desktops](/fae/servers/desktop-kinds/) |
| `/etc/fae/profiles.toml` | [Files that follow people](/fae/many-servers/files-that-follow/) |
| `/etc/fae/rooms.toml` | [Chat rooms](/fae/servers/chat-rooms/) |
| `/etc/fae/recordings.toml` | [Recordings](/fae/servers/recordings/) |
| `/etc/fae/history.toml` | [History in the console](/fae/servers/console/#history) |
| `/etc/pam.d/fae` | How passwords are checked, and who can sign in |
| `/etc/fae/people.toml` | [Groups, aliases and blocks](/fae/use/people/) for everyone |
| `~/.config/fae/policy.cedar` | [Policies](/fae/servers/policies/) of a desktop's owner |
| `~/.config/fae/people.toml` | [Whom you let in](/fae/use/people/), with groups, aliases and blocks |
| `~/.config/fae/openid.toml`, `certificates.toml` | [OAuth and PKI](/fae/use/signing-in/) for your own desktops, as in `/etc/fae` |
| `~/.config/fae/service.toml` | Port and certificate of [your own service](/fae/use/service/) |

## Data

| Folder | Content |
| --- | --- |
| `/etc/fae/tokens` | Hashes of [tokens for programs](/fae/servers/api/) |
| `/var/lib/fae/history` | History for the console |
| `/var/lib/fae/rooms` | Messages in chat rooms |
| `/var/log/fae` | [Audit log](/fae/servers/audit/) of a managed server |
| `~/.local/state/fae` | Each person's desktops, recordings and audit log |
