---
title: Time travel and recording
description: Go back to what was on your screen earlier, search it, ask about it, and record a virtual desktop.
---

Go back to what was on your screen earlier, such as an error message that you closed too quickly, or a website that you had open last week. You can search for text that
was on the screen, ask an AI agent about it, or record a virtual desktop to show it to others later.

There are two ways to record, and both are off until you turn them on in the settings:

- **Time travel** runs all the time, so that you can go back to something that you didn't know you would need.
- **Record this desktop** is for one occasion, such as a demonstration. You start it and stop it.

While either is on, a red mark shows that to everyone in the virtual desktop.

:::caution
Whatever is on the screen is in the recording, including a password that a program shows. So are pointers, drawings, sound and the voices of
calls. What you type, the chat, the whiteboard and cameras are not.
:::

## Time travel

Open **Recording** in the settings and choose how much to keep: an hour, a week, a year, any number of days, or everything.

Your history stays when a virtual desktop ends, and goes on in the next one. Each day is one recording, and days that are older than you chose are deleted. If the disk gets full, the oldest go first.

To choose, consider your disk: work with text needs about 5 MB for each minute, and video much more. When nothing happens on the screen, nothing is added.

To delete what is there already, open the list of recordings and delete the days. Choosing less, or **Off**, isn't enough for that.

## Timeline and search

Choose **Show** next to **Recordings**, and then a day. Move the pointer along the timeline to see which programs were open:

![A timeline at the bottom of the picture. It shows which app was in front, with a preview of a terminal.](../../../assets/time-travel.webp)

To find a word that you saw, an app or a window, choose the magnifying glass or press <kbd>Ctrl</kbd> <kbd>F</kbd>. The text on your screen is read only on the computer that has the virtual desktop, and isn't sent anywhere.

## AI agents

If you have added an [AI agent](/fae/desktops/agents/), it can search for you:

![A question about earlier work, answered beside a recording of the virtual desktop.](../../../assets/history.webp)

- **In everything you did**: open the list of recordings, type a question such as "What did the flight cost?" and choose **Ask**. The answer comes with
  the moments that the agent found. Choose one to see the screen as it was then.
- **In one recording**: drag over a part of the timeline and choose **Ask an agent**, for example to have that hour summarized.

Only you see the answers. The agent gets the names of apps and windows and the text from the screen, but no pictures. If its AI model
belongs to another company, that company gets them too.

## Storage

You find your recordings in `~/.local/state/fae/recordings` on the computer that has the virtual desktop. They are encrypted, so if you copy them elsewhere, copy the keys in
`recording-keys` next to that folder too. You can play them only in Fae, because there is no export yet.

In your own virtual desktops, only you can record, watch and delete. On a shared server, the administrator can [change this and limit how much is
kept](/fae/administration/security/recording-settings/).
