---
title: Accessibility
description: Use a virtual desktop with only a keyboard, with a screen reader or with larger text.
---

## Keyboard

Press <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Period</kbd> to open the panel, or <kbd>Ctrl</kbd> <kbd>Command</kbd> <kbd>Period</kbd> on a Mac:

![The panel with Settings, Whiteboard and Files. Tab moves a blue outline from one to the next, and Space opens the one that it is on.](../../../assets/keyboard.webp)

<kbd>Escape</kbd> takes you back to your programs.

To go straight to the settings, press <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Comma</kbd>, or <kbd>Ctrl</kbd> <kbd>Command</kbd> <kbd>Comma</kbd>
on a Mac.

## Screen reader

Your own screen reader reads the panel and the settings. For the programs in the virtual desktop, install Orca on the server:

```sh
# Debian and Ubuntu
sudo apt install orca speech-dispatcher espeak-ng

# Red Hat, Rocky and Fedora
sudo dnf install orca speech-dispatcher
```

Then make it start with every new virtual desktop. You can do this over SSH, before you connect:

```sh
mkdir -p ~/.config/autostart
cat > ~/.config/autostart/orca.desktop <<END
[Desktop Entry]
Type=Application
Name=Orca
Exec=orca
END
fae start
```

## Larger text

Open the settings and choose a lower **Resolution**. Everything in the virtual desktop gets larger:

![The same spreadsheet in the same window. Its text is larger with 1280 × 720 than with Automatic.](../../../assets/larger.webp)

To make the panel and the settings larger, zoom the page in a browser. In the app, change the scale of your own system.
