---
title: Accessibility
description: Use a virtual desktop without a mouse, with a screen reader or with larger text.
---

This page is for people who use a computer without a mouse, with a screen reader or with larger text. There are two parts to that. Fae's own controls,
such as the panel and the settings, work with a keyboard and a screen reader like those of any other program. What is inside the virtual desktop reaches you as a
video, which your own screen reader can't read. For that, you turn on the accessibility tools of the desktop itself.

## Keyboard

<kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Period</kbd> takes the keyboard from the virtual desktop to Fae's panel. On a Mac, it is
<kbd>Ctrl</kbd> <kbd>Command</kbd> <kbd>Period</kbd>. There, <kbd>Tab</kbd> goes to the next control and <kbd>Space</kbd> uses it.
<kbd>Escape</kbd> closes what is open and brings you back to the desktop.

[Keyboard shortcuts](/fae/reference/shortcuts/) has the others.

## Screen readers

The screen reader of your computer reads the panel, the settings, the chat, files and recordings. It can't read the virtual desktop, because that is a
video.

For the virtual desktop, run a second screen reader inside it. You hear it with the desktop's sound. This installs and starts Orca:

```sh
sudo apt install orca speech-dispatcher espeak-ng     # Debian and Ubuntu
sudo dnf install orca speech-dispatcher               # Red Hat, Rocky and Fedora
orca
```

If both screen readers use the same keys, the one on your computer gets them first. Give them different modifier keys.

## Larger text

In the app, Fae's text follows the scale of your system. In a browser, zoom the page. To make the virtual desktop itself larger, choose a lower
**Resolution** in the settings, or change the scale in the desktop environment.
