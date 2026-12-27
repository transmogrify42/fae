---
title: Configuration files
description: Every file that administrators can write, and where data is stored.
---

This is a list of every file with settings for Fae, and of the folders where Fae keeps its data. Use it to find the right file, or to see what to back up. Each
file links to the page that explains it.

Fae works without any of these files. You write one only when you want something other than the default. Most changes apply right away, and the linked
pages say where that isn't so.

## Settings

| File | Purpose |
| --- | --- |
| `/etc/fae/service.env` | [Certificate](/fae/administration/server/certificates/) for a shared server |
| `/etc/fae/banner.md` | [Text before signing in](/fae/administration/server/setup/#change-the-sign-in-page) |
| `/etc/fae/page.toml` | [Look of the sign-in page](/fae/administration/server/setup/#change-the-sign-in-page) |
| `/etc/fae/policy.cedar` | [Policies](/fae/administration/security/policies/) |
| `/etc/fae/openid.toml` | [OAuth](/fae/administration/users/authentication/oauth/) |
| `/etc/fae/saml.toml` | [SAML](/fae/administration/users/authentication/saml/) |
| `/etc/fae/certificates.toml` | [PKI: personal certificates and smart cards](/fae/administration/users/authentication/pki/) |
| `/etc/fae/kerberos.toml` | [Kerberos](/fae/administration/users/authentication/kerberos/) |
| `/etc/fae/accounts.toml` | [Automatic accounts](/fae/administration/users/managing-users/#linux-accounts) |
| `/etc/fae/devices.toml` | [Managed computers](/fae/administration/security/policies/#examples) |
| `/etc/fae/servers.toml` | [Servers behind a gateway](/fae/administration/clusters/gateway/), and [autoscaling](/fae/administration/clusters/autoscaling/) |
| `/etc/fae/gateways.toml` | Gateways that can sign people in on this server. Written by `fae service trust` |
| `/etc/fae/pools.toml` | [Desktop types](/fae/administration/server/desktop-types/) |
| `/etc/fae/recordings.toml` | [Recordings](/fae/administration/security/recording-settings/) |
| `/etc/fae/history.toml` | [History in the admin console](/fae/administration/server/admin-console/#how-long-history-is-kept) |
| `/etc/pam.d/fae` | How passwords are checked, and who can sign in |
| `/etc/fae/people.toml` | [Groups](/fae/administration/users/groups/), aliases and [blocks](/fae/administration/users/managing-users/) for everyone |
| `~/.config/fae/policy.cedar` | [Policies](/fae/administration/security/policies/) of a desktop's owner |
| `~/.config/fae/people.toml` | [Whom you let in](/fae/collaboration/sharing/), with groups, aliases and blocks |
| `~/.config/fae/openid.toml` | [OAuth](/fae/administration/users/authentication/oauth/) for your own desktops |
| `~/.config/fae/certificates.toml` | [PKI](/fae/administration/users/authentication/pki/) for your own desktops |
| `~/.config/fae/service.toml` | Port and certificate of [your own service](/fae/desktops/managing/#choose-from-all-your-desktops) |

## Data

| Folder | Content |
| --- | --- |
| `/etc/fae/tokens` | Hashes of [tokens for programs](/fae/administration/server/api/) |
| `/var/lib/fae/history` | History for the admin console |
| `/var/log/fae` | [Audit log](/fae/administration/security/audit-log/) of a shared server |
| `~/.local/state/fae` | Each person's desktops, recordings and audit log |
