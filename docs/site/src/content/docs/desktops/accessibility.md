---
title: Accessibility
description: Use a desktop without a mouse, with a screen reader or with larger text.
---

A desktop reaches you as a video, with Fae's own controls around it. Those controls work with a keyboard and a screen reader like the ones of any
other program. For what is inside the desktop, you use the tools of the desktop itself.

## Without a mouse

<kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Period</kbd> takes the keyboard from the desktop to Fae's panel. On a Mac, it is
<kbd>Ctrl</kbd> <kbd>Command</kbd> <kbd>Period</kbd>. There, <kbd>Tab</kbd> goes to the next control and <kbd>Space</kbd> uses it.
<kbd>Escape</kbd> closes what is open and brings you back to the desktop.

[Keyboard shortcuts](/fae/reference/shortcuts/) has the others.

## With a screen reader

The screen reader of your computer reads the panel, the settings, the chat, files and recordings. It can't read the desktop, because that is a
video.

For the desktop, run a second screen reader inside it. You hear it with the desktop's sound. This installs and starts Orca:

```sh
sudo apt install orca speech-dispatcher espeak-ng     # Debian and Ubuntu
sudo dnf install orca speech-dispatcher               # Red Hat, Rocky and Fedora
orca
```

If both screen readers use the same keys, the one on your computer gets them first. Give them different modifier keys.

## Larger text

In the app, Fae's text follows the scale of your system. In a browser, zoom the page. To make the desktop itself larger, choose a lower
**Resolution** in the settings, or change the scale in the desktop environment.
