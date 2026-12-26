---
title: Work with others
description: Share a desktop, point, draw, chat and call.
sidebar:
  order: 3
---

## Invite someone

People who can sign in connect with `fae server:32` after you [let them in](/fae/use/people/). For everyone else, make a link for
each person:

```sh
# Ana can watch
fae share Ana 32

# Ben can use the mouse and keyboard, in a browser
fae share Ben 32 --control --browser
```

:::caution
Someone with control can do everything that you can: open your files, and use every website and program where you are
signed in.
:::

See who is connected, change what they may do, or end their connection:

```sh
fae people 32
fae people 32 --control Ana
fae people 32 --watch Ana
fae people 32 --remove Ana
```

You can do the same in the panel. Guests can ask for control there, and you can give it or take it back.

![The panel, open at the top of a desktop. Ana can control, and Ben can only watch.](../../../assets/panel.webp)

## Point and draw

Everyone sees the pointers of the others, with their names. In the panel, choose how your own pointer looks to the others.

- **Draw** draws over the desktop, with pens, shapes and text. Its spotlight shows everyone where to look. Programs in the desktop
  aren't affected.
- **Whiteboard** opens an empty page for everyone. You can save it as a picture. It is gone when the desktop ends.

## Chat

**Chat** reaches the people who are in the desktop. Someone who joins later can read what was written before. You can use
Markdown and paste images. The chat is gone when the desktop ends.

The chat opens at the right of the desktop. The button beside its close button moves it to the left or the bottom, or into a
window of its own, for example for another monitor. Fae remembers what you choose. On a phone, the chat is over the desktop.

![The chat at the right of a desktop, with messages from three people and an agent.](../../../assets/chat.webp)

If your organization has set up [rooms for teams](/fae/servers/chat-rooms/), they are in the chat too, and their messages stay.

## Call

**Call** starts a call with everyone in the desktop. The others can join with their microphone, just listen, or decline.

- No microphone or camera is on until its owner turns it on.
- The buttons next to the panel mute you, show your camera and leave the call.
- A green ring marks whoever is talking.
- If the desktop is being recorded, everyone reads that before joining. The recording then includes the voices, but not the
  cameras.
