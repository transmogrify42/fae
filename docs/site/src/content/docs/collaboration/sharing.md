---
title: Sharing
description: Let other people watch your virtual desktop or use it with you.
---

Let other people into one of your virtual desktops, to look at a problem together, to work on something, or to show it to a whole class. Everyone sees the same
screen at the same time. For each person, you decide whether they can only watch, or also use the mouse and keyboard. Until you share a virtual desktop, nobody else can
open it.

:::caution
Someone with control can do everything that you can. They can open your files, and use every website and program where you are signed
in. Give control only to people whom you trust with that.
:::

## Links

Send a link to someone who has no account with you. Make one for each person, with the name that the others will see:

```sh
fae share Ana 32                       # Ana can watch
fae share Ben 32 --control             # Ben can use the mouse and keyboard
fae share Eva 32 --browser             # opens in a browser, with nothing to install
```

Send them the link that you get. They have to open it within a day. After that, it works only on that computer, as often as they like.

## Users and groups

For people who come back often, allow them by name. They then sign in, and need no link:

```sh
fae allow andy 32             # Andy can watch desktop 32
fae allow andy 32 --control   # and use the mouse and keyboard
fae allow andy                # can watch all your desktops, also later ones
fae disallow andy             # ends all of that
```

Andy opens the virtual desktop like you do, with `fae server:32`, and signs in as themself.

`andy` is the name that Andy signs in with. If that is an account at an OAuth provider or a certificate, use its name, even if they have never been
here before:

```sh
fae allow andy@example.com 32
fae allow "CN=Andy,O=Example" 32
```

If you often let the same people in, [make them a group](/fae/administration/users/groups/) and allow that. If they should sign in with a
password or an SSH key, [add them first](/fae/administration/users/managing-users/).

## Guests

Let in everyone who can reach the computer, without signing in, for example for a talk or a demonstration. They can only watch:

```sh
fae allow guest 32
fae disallow guest
```

## Participants

See who is connected, give someone control, take it back or remove them, in the panel at the top of the virtual desktop. People who watch can ask you for control there.

![The panel, open at the top of a virtual desktop. Ana can control, and Ben can only watch.](../../../assets/panel.webp)

You can do the same in a terminal:

```sh
fae people 32
fae people 32 --control Ana
fae people 32 --watch Ana
fae people 32 --remove Ana
```
