---
title: Keyboard and screen readers
description: Use a desktop without a mouse or with a screen reader.
sidebar:
  order: 9
---

## Without a mouse

<kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Period</kbd> moves the keyboard from the desktop to the panel. On macOS it is
<kbd>Ctrl</kbd> <kbd>Command</kbd> <kbd>Period</kbd>.

- <kbd>Tab</kbd> goes to the next control, and <kbd>Space</kbd> uses it.
- <kbd>Escape</kbd> closes what is open. The keyboard returns to the desktop.

[All shortcuts](/fae/use/window/#shortcuts) work in the app and in browsers.

## With a screen reader

The screen reader of your computer describes the panel, the settings, the chat, files and recordings. It can't describe
the desktop, because that arrives as video.

Run a second screen reader in the desktop, and you hear it with the desktop's sound. For example, install Orca on the
server and start it in the desktop:

```sh
sudo apt install orca speech-dispatcher espeak-ng     # Debian and Ubuntu
sudo dnf install orca speech-dispatcher               # Red Hat, Rocky and Fedora
orca
```

Both screen readers may use the same keys. The one on your computer gets them first, so give them different modifier keys.

## Larger text

In the app, text follows the scale of your system. In a browser, zoom the page. To make the desktop itself larger, choose a
lower **Resolution** in the settings, or change the scale in the desktop environment.
