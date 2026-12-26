---
title: Recordings and time travel
description: Record a desktop, search what was on the screen, and look at it again.
sidebar:
  order: 8
---

## Record

Open the settings and turn on **Record this desktop**. In the app, it is under **Recording**. A red mark shows everyone in the desktop that it is being recorded.

A recording has the picture, the sound, the pointers and drawings, and the voices of calls. It doesn't have the chat, the
whiteboard, cameras or your keystrokes. Anything that an app shows on the screen is in the recording, including passwords.

You can play recordings only in Fae. There is no export yet.

## Look back

Turn on **Time travel** in the same place, and choose how much to keep: an hour, a week, a year, any number of days, or
everything. What you saw stays after a desktop ends, and your next desktops keep it too. Each day is one recording, and goes away
when all of it is older than you chose.

Mostly text and little movement needs about 5 MB for a minute in which something happens on the screen. Video needs much more.
If the disk gets full, the oldest days go first. The more you keep, the longer a question about everything takes.

You can choose something else at any time. More counts for the days that are already there as well. Less, or **Off**, counts
only from then on, so that a wrong click never deletes your history. You can delete days in the list of recordings.

To look back, choose **Show** next to **Recordings**, and then a day. Hold the pointer over the timeline to see
what was open at that time:

![A timeline at the bottom of the picture. It shows which app was in front, with a preview of a terminal.](../../../assets/time-travel.webp)

## Search

The text on the screen is read while a recording is made, on the desktop's own computer. Choose the magnifying glass, or press
<kbd>Ctrl</kbd> <kbd>F</kbd> while you watch, and search for a word, an app or a window. The timeline shows which app was in
front at each moment.

If the desktop has an [AI agent](/fae/use/agents/), drag over a part of the timeline and choose **Ask an agent**. The agent gets
the names of the apps and windows and the text from that part, but no pictures. Only you see the answer.

## Ask about everything

Open the list of recordings, type a question such as "What did the flight cost?" and choose **Ask**, or press
<kbd>Enter</kbd>. The agent looks through all recordings that are there, also from desktops that have ended, and answers with the
moments that it found. Choose one to see the screen as it was then.

For this, the agent gets a list of the windows that were open and when, and the text around the words that it searches for. If your
agent uses a model from another company, that company gets them too.

## Where recordings are

Recordings are encrypted files in `~/.local/state/fae/recordings` on the desktop's computer. Their keys are in
`recording-keys` next to that folder. By default, only the desktop's owner can record, watch and delete. Administrators can
[change this](/fae/servers/recordings/).
