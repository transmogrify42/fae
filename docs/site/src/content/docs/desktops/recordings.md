---
title: Time travel and recording
description: Go back to what was on your screen, search it, and record a virtual desktop.
---

You closed an error message before you could read it, or you can't find the website that you had open last week. With time travel on, you can go back to any moment and see what was on the screen of your virtual
desktop. You can also record on purpose, for example to show a colleague how something is done.

Both are off until you turn them on. When they are on, everyone in the virtual desktop sees a mark at the top of the window.

:::caution
A recording has everything that is on the screen, also passwords that a program shows, and the sound, including voices in calls. It doesn't have what you type, the chat, the whiteboard or the cameras of a call.
:::

## Time travel

Move the pointer to the top edge of the window, choose **Settings** in the toolbar, then **Screen recording**, and choose next to **Time travel** how much to keep, from an hour to forever. From then on, you can go back to anything on the
screen.

You have to turn on time travel only once. It continues in the virtual desktops that you start later.

## Timeline

To go back, open **Screen recording** in the settings. In a browser, choose **Show** next to **Saved recordings** there. Time travel makes one recording for each day. Open one, and move the pointer along the timeline to find the moment:

![A timeline with a stretch of color for each program, and a small picture of the terminal that was open at that moment.](../../../assets/timeline.webp)

Click on the timeline to see that moment in full size, or play the recording from there.

## Search

If you remember a word that was on the screen, search for it. Choose the magnifying glass above the recording, or press <kbd>Ctrl</kbd> <kbd>F</kbd>, or <kbd>Command</kbd> <kbd>F</kbd> on a Mac:

![The word run-2 is found in the terminal, with the time when it was on the screen.](../../../assets/search-recording.webp)

You can also search for the name of a program or the title of a window. To search all days at once, use the search field in the list of recordings.

The text is read from the screen on the server, and isn't sent anywhere else.

## AI agents

If you have set up an [AI agent](/fae/desktops/agents/), you can ask about your recordings instead of searching:

- **All recordings:** type a question such as "What did the flight cost?" in the list of recordings, and choose **Ask**. With the answer, you get links to the moments that it is based on.
- **Part of a recording:** drag over a part of the timeline and choose **Ask an agent**, for example to get a summary of that hour.

![The question What did I change in the spreadsheet, and the answer of the agent.](../../../assets/ask-recording.webp)

Only you see the answers. The agent receives the text that was on the screen and the names of programs and windows, but no pictures. If the agent uses the AI model of another company, that company receives them too.

## Recording

To record something specific, turn on **Record this desktop** in the settings, and turn it off when you are done. The recording is in the same list as those of time travel.

## Export

Recordings play only in Fae. To show one to someone who doesn't use Fae, or to edit it, export it as an MP4 video, which other players and video editors can open. The video has the sound of the recording, and everyone's pointers and drawings.

To export a whole recording, move the pointer over it in the list of recordings and choose **Export**. To export only a part, open the recording, drag over that part of the timeline, and choose **Export** next to the timeline.

The server makes the video, which can take several minutes for a long recording, and then it is downloaded to the local computer. Unlike the recording, the video isn't encrypted, so anyone who has the file can watch it.

On a shared server, a [policy](/fae/administration/security/policies/) that stops people from downloading files also stops them from exporting recordings.

## Storage

Recordings are in your home folder on the server, in `~/.local/state/fae/recordings`. How much space they need depends on what you do:

| On the screen | Space for an hour |
| --- | --- |
| Nothing changes | None |
| Typing | About 20 MB |
| Full pages of new text all the time | About 300 MB |
| Moving 3D or video | Up to 4 GB |

Days that are older than you chose are deleted, and if the disk is full, the oldest ones first. To delete something yourself, open the list of recordings and delete it there. If you only turn off time travel, what you
have already is kept.

The recordings are encrypted. If you copy them to another computer, also copy the keys in the folder `recording-keys` next to them.

On a shared server, the administrator can [limit how much is kept](/fae/administration/security/recording-settings/), or decide who can record.
