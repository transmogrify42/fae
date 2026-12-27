---
title: Groups
description: Allow and block several people together, with your own groups or those of your provider.
---

A group is a name for several people, such as `team` or `students`. Instead of allowing or blocking each of them, you do it once for the group. When someone joins or
leaves, you only change the group. If your sign-in provider has groups already, Fae can use those.

You can make groups for your own virtual desktops. On a shared server, an administrator can also make them for everyone, with `sudo` in front of the command or
under **Users** in the [admin console](/fae/administration/server/admin-console/).

## Managing groups

A group is made when you add the first person to it:

```sh
fae group add team andy zoe@example.com
fae group list
fae group remove team andy   # Andy is no longer in it
fae group remove team        # the group is gone
```

## Sharing

Everyone can do this for their own virtual desktops, also on a shared server:

```sh
fae allow team                 # can watch all your desktops
fae allow team 32 --control    # can use desktop 32
fae disallow team
```

`fae block team` keeps all of them out.

## Provider groups

Your sign-in provider probably has groups, and certificates have organizational units. Fae knows someone's groups when they sign in. Write
`group:` in front of the name, so that Fae doesn't take it for a person:

```sh
fae allow group:engineers
fae group add team group:engineers
```

For OAuth and SAML, the settings say where the provider puts the groups, such as
[`groups-claim`](/fae/administration/users/authentication/oauth/#settings). On a shared server, the Linux groups of someone's account count too.

## Policies

All of these groups work in [policies](/fae/administration/security/policies/):

```cedar
forbid (principal, action == Fae::Action::"fileDownload", resource)
unless { principal in Fae::Group::"engineers" };
```
