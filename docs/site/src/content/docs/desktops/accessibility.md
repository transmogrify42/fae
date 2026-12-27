---
title: Accessibility
description: Use a virtual desktop without a mouse, with a screen reader or with larger text.
---

## Keyboard

To open the panel without a mouse, press <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Period</kbd>, or <kbd>Ctrl</kbd> <kbd>Command</kbd>
<kbd>Period</kbd> on a Mac. Then press:

- <kbd>Tab</kbd> to go to the next control
- <kbd>Space</kbd> to use it
- <kbd>Escape</kbd> to close the panel and go back to the virtual desktop

[Keyboard shortcuts](/fae/reference/shortcuts/) has the rest.

## Screen readers

To hear the programs in a virtual desktop, start a screen reader inside it. In a terminal there, this installs and starts Orca:

```sh
sudo apt install orca speech-dispatcher espeak-ng     # Debian and Ubuntu
sudo dnf install orca speech-dispatcher               # Red Hat, Rocky and Fedora
orca
```

For the panel, settings and chat, use the screen reader on your own computer.

If both use the same keys, change the modifier key in one of them. Otherwise, only the one on your own computer reacts.

## Larger text

To make everything in the virtual desktop larger, open the settings and choose a lower **Resolution**. To make only its text larger, change the scale in the settings of
the desktop environment.

To make the panel, settings and chat larger, change the scale of your own system, or zoom the page in a browser.
