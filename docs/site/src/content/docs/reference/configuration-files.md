---
title: Configuration files
description: All files with settings, and the folders where data is stored.
---

Fae works without any configuration files. You only create a file if you want to change something, and the page behind each link explains what to write into it. Most changes apply right away.

These lists are also useful for a backup.

## For a shared server

An administrator writes these files. They count for everyone on the server:

| File | Purpose |
| --- | --- |
| `/etc/fae/service.env` | [Certificate](/fae/administration/server/certificates/) for a shared server |
| `/etc/fae/banner.md` | [Text before signing in](/fae/administration/server/setup/#sign-in-page) |
| `/etc/fae/page.toml` | [Look of the sign-in page](/fae/administration/server/setup/#sign-in-page) |
| `/etc/fae/policy.cedar` | [Policies](/fae/administration/security/policies/) |
| `/etc/fae/openid.toml` | [OAuth](/fae/administration/users/authentication/oauth/) |
| `/etc/fae/saml.toml` | [SAML](/fae/administration/users/authentication/saml/) |
| `/etc/fae/certificates.toml` | [PKI: personal certificates and smart cards](/fae/administration/users/authentication/pki/) |
| `/etc/fae/kerberos.toml` | [Kerberos](/fae/administration/users/authentication/kerberos/) |
| `/etc/fae/accounts.toml` | [Automatic accounts](/fae/administration/users/managing-users/#linux-accounts) |
| `/etc/fae/devices.toml` | [Managed computers](/fae/administration/security/policies/#examples) |
| `/etc/fae/servers.toml` | [Servers behind a gateway](/fae/administration/clusters/gateway/), and [autoscaling](/fae/administration/clusters/autoscaling/) |
| `/etc/fae/gateways.toml` | Gateways that can sign people in on this server. Created by `fae service trust` |
| `/etc/fae/pools.toml` | [Desktop types](/fae/administration/server/desktop-types/) |
| `/etc/fae/recordings.toml` | [Recordings](/fae/administration/security/recording-settings/) |
| `/etc/fae/video.toml` | [Highest video bitrate](/fae/administration/server/setup/#video-bitrate) |
| `/etc/fae/history.toml` | [History in the admin console](/fae/administration/server/admin-console/#usage-history) |
| `/etc/fae/idle.toml` | When to suspend and end [unused virtual desktops](/fae/administration/server/setup/#unused-virtual-desktops) |
| `/etc/pam.d/fae` | How passwords are checked, and who can sign in |
| `/etc/fae/people.toml` | [Groups](/fae/administration/users/groups/), aliases and [blocks](/fae/administration/users/managing-users/) for everyone |

## For your own virtual desktops

These files are in your home folder, and you don't have to be an administrator to change them:

| File | Purpose |
| --- | --- |
| `~/.config/fae/policy.cedar` | [Policies](/fae/administration/security/policies/) for your own virtual desktops |
| `~/.config/fae/people.toml` | [Whom you let in](/fae/collaboration/sharing/), with groups, aliases and blocks |
| `~/.config/fae/openid.toml` | [OAuth](/fae/administration/users/authentication/oauth/) for your own virtual desktops |
| `~/.config/fae/certificates.toml` | [PKI](/fae/administration/users/authentication/pki/) for your own virtual desktops |
| `~/.config/fae/idle.toml` | When to suspend and end your own [unused virtual desktops](/fae/administration/server/setup/#unused-virtual-desktops) |
| `~/.config/fae/service.toml` | Port and certificate of the address with [all your virtual desktops](/fae/desktops/managing/#listing-virtual-desktops) |

## Data

| Folder | Content |
| --- | --- |
| `/etc/fae/tokens` | Hashes of [tokens for programs](/fae/administration/server/api/) |
| `/var/lib/fae/history` | History for the admin console |
| `/var/log/fae` | [Audit log](/fae/administration/security/audit-log/) of a shared server |
| `~/.local/state/fae` | Each person's virtual desktops, recordings and audit log |
