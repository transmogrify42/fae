---
title: Sharing
description: Let other people watch your virtual desktop, or use it together with you.
---

When you share a virtual desktop, other people see the same screen as you, at the same time. You can solve a problem together, work on the same model, or show something to a whole class. Nobody else can open your virtual desktops until you share them.

For each person, you choose between two things:

- **Watching:** they see the screen and hear the sound, but can't change anything.
- **Control:** they can also use the mouse and keyboard, together with you.

:::caution
Someone with control can do everything that you can. They can open your files, and use every website and program where you are signed in. Give control only to people whom you trust with that.
:::

## Sharing with a link

A link is the quickest way to let someone in, because they don't need an account. Make one for each person on the server, with the name that the others will see, and the name or number of your virtual desktop:

```sh
fae share Ana work             # Ana can watch
fae share Ben work --control   # Ben also gets control
```

The link opens in the Fae app. If someone doesn't have the app, add `--browser` to make a link that opens in their browser.

Send each person their own link. They have to open it within a day. From then on, they can come back with it on the same computer, but nobody can use it on another one.

## Sharing with people who sign in

If you work with someone regularly, let them in with the name of their account instead of sending a link:

```sh
fae allow andy work             # Andy can watch
fae allow andy work --control   # Andy also gets control
fae allow andy                  # Andy can watch all of them
```

Without the name of a virtual desktop, this also applies to those that you start later.

Andy opens the virtual desktop with `fae server:work`, and signs in with their own account.

If people sign in with OAuth or a certificate, use the name from that:

```sh
fae allow andy@example.com work
fae allow "CN=Andy,O=Example" work
```

If people don't have an account on the server yet, [add them as users](/fae/administration/users/managing-users/). To let in several people at once, use the name of a [group](/fae/administration/users/groups/).

To stop sharing with someone, use the same name:

```sh
fae disallow andy
```

## Sharing with everyone

For a talk or a demonstration, you can let people watch without a link and without signing in. Everyone who can reach the server can then open the virtual desktop:

```sh
fae allow guest work
fae disallow guest work   # when you are done
```

## People in your virtual desktop

While others are connected, you see a circle for each of them at the top of the window. Choose the circles to see everyone's name, give or take away control, or remove someone:

![Ana can control and Ben can only watch. The switch next to a name gives and takes away control, and the cross removes a person.](../../../assets/people-control.webp)

People who watch can also ask you for control. You then see their name at the top of the window, and choose **Allow** or **Decline**:

![Ana is requesting control, with the buttons Decline and Allow.](../../../assets/request-control.webp)

On the server, you can do the same with commands:

```sh
fae people work                  # who is connected
fae people work --control Ana
fae people work --watch Ana
fae people work --remove Ana
```

Someone whom you remove can't come back with the same link.
