---
title: Groups
description: Allow and block several people together, with your own groups or those of your provider.
---

Allow or block several people at once by putting them into a group, such as `team` or `students`. When someone joins or leaves, you only change the group. If your sign-in provider has groups already, you can use those.

You can make groups for your own virtual desktops. On a shared server, an administrator can also make them for everyone, with `sudo` in front of the command or
under **Users** in the [admin console](/fae/administration/server/admin-console/).

## Managing groups

Add people to a group. A new name makes a new group:

```sh
fae group add team andy zoe@example.com
fae group list
fae group remove team andy   # Andy is no longer in it
fae group remove team        # the group is gone
```

## Sharing

Share with a group like with a single person. This also works on a shared server:

```sh
fae allow team                 # can watch all your desktops
fae allow team 32 --control    # can use desktop 32
fae disallow team
```

`fae block team` keeps all of them out.

## Provider groups

Use the groups that your sign-in provider already has, or the organizational units in certificates. Write `group:` in front of the name:

```sh
fae allow group:engineers
fae group add team group:engineers
```

For OAuth and SAML, the settings say where the provider puts the groups, such as
[`groups-claim`](/fae/administration/users/authentication/oauth/#settings). On a shared server, the Linux groups of someone's account count too.

Groups also work in [policies](/fae/administration/security/policies/), as `Fae::Group::"engineers"`.
