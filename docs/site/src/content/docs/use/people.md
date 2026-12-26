---
title: Let people in
description: Give people and groups access to your desktops, block them, and protect a desktop with a password.
sidebar:
  order: 2.5
---

Nobody else can open your desktops until you allow it.

```sh
fae allow andy 32             # andy can watch desktop 32
fae allow andy 32 --control   # and use the mouse and keyboard
fae allow andy                # all your desktops
fae disallow andy
```

:::caution
Someone with control can do everything that you can: open your files, and use every website and program where you are
signed in.
:::

Andy then connects with `fae server:32` and signs in. To let someone in without an account of any kind, [send them a
link](/fae/use/sharing/).

## Add people

With OAuth and PKI you don't add anyone. The provider or the authority says who they are, and you can allow them before they have
ever signed in:

```sh
fae allow andy@example.com 32
fae allow "CN=Andy,O=Example" 32
```

If people sign in with a password or an SSH key, add them first:

```sh
fae user add andy                      # asks for a password
fae user add andy --ssh-key andy.pub
fae user list
fae user remove andy
```

## Groups

```sh
fae group add team andy zoe@example.com
fae allow team
```

Groups that your OAuth provider knows work too, and so do the OUs in certificates. Write `group:` in front of them, so that Fae
doesn't take them for a person:

```sh
fae allow group:engineers
fae group add team group:engineers
```

## Guests

`guest` is everyone who hasn't signed in:

```sh
fae allow guest 32
```

Then anyone who can reach the computer can watch this desktop.

## Block someone

```sh
fae block andy@example.com
fae unblock andy@example.com
```

This ends their connections at once. It counts more than everything that lets them in, also if the provider still has their account. You
can block groups too.

## One person with several identities

The same name from two ways to sign in is two different people. An alias says that they are one:

```sh
fae alias add andy andy@example.com "CN=Andy,O=Example"
```

They then have the same desktops and rights.

## A password for a desktop

This is one more lock, on top of signing in:

```sh
fae password 32
fae password 32 --remove
```

Everyone has to enter it each time they connect, and so do you. After a short loss of the network, Fae doesn't ask again.

## Make a link for someone

If someone can't sign in from where they are, make a one-time link for them:

```sh
fae url 32 --for andy
```

Whoever opens it is Andy to Fae, and can do what Andy may do. It works once and for this desktop only. On a managed server, only
administrators can make links for others.

## The settings file

These commands change `~/.config/fae/people.toml`. You can edit it yourself, and changes apply at once. For finer rules, such as no
copying out of the desktop, [write a policy](/fae/servers/policies/).
