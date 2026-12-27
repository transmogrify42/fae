---
title: Groups
description: Share with several people at once, with your own groups or those of your sign-in provider.
---

If you often share with the same people, put them into a group, such as `team` or `students`. You then share with the group instead of with each person. When someone new joins, you only add them to the group, and they can open everything that the others can.

If your organization has groups already, you can [use those](#groups-from-your-provider) and don't have to make your own.

## Managing groups

Add people to a group with the names that they sign in with. If the group doesn't exist, it is created:

```sh
fae group add team andy zoe@example.com
```

To see your groups, or to remove someone:

```sh
fae group list
fae group remove team andy   # removes Andy from the group
fae group remove team        # deletes the group
```

These groups are only for your own virtual desktops. On a shared server, an administrator can make groups for everyone, with `sudo` in front of the command or under **Users** in the [admin console](/fae/administration/server/admin-console/).

## Using a group

Use the name of a group like the name of a person:

```sh
# The team can watch
fae allow team work

# The team can also use the mouse and keyboard
fae allow team work --control
fae disallow team
```

`fae block team` keeps everyone in the group out. In [policies](/fae/administration/security/policies/), you write the group as `Fae::Group::"team"`.

## Groups from your provider

When people sign in with OAuth or SAML, the provider can also send the groups that they are in. With PKI, the organizational units in a certificate are the groups. On a shared server, the Linux groups of each account count too.

Write `group:` in front of the name of such a group:

```sh
fae allow group:engineers work

# Everyone in engineers is now also in team
fae group add team group:engineers
```

If this doesn't work, check the setting for groups at your provider and in Fae, such as [`groups-claim`](/fae/administration/users/authentication/oauth/#settings) for OAuth.
