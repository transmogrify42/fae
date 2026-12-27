---
title: Accessibility
description: Use a virtual desktop with only a keyboard, with a screen reader or with larger text.
---

## Keyboard

If you don't use a mouse, you can still reach everything in Fae. In your programs, use the keyboard as you always do.

Fae's own controls, such as the settings and file transfer, are in the panel. This is a small bar at the top of the window, which stays hidden until you
open it:

![A spreadsheet in a virtual desktop. The panel is a small bar in the middle of the top edge, with Settings, Whiteboard and Files.](../../../assets/panel-place.webp)

With a mouse, you open it by moving the pointer to the top edge. With the keyboard, press <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Period</kbd>, or
<kbd>Ctrl</kbd> <kbd>Command</kbd> <kbd>Period</kbd> on a Mac. A blue outline shows which button you are on:

![Tab moves the blue outline from Settings to Whiteboard, and Space opens the whiteboard.](../../../assets/keyboard.webp)

When you are done, press <kbd>Escape</kbd> to go back to your programs.

## Screen reader

If you use a screen reader such as NVDA, VoiceOver or Orca on your own computer, it reads Fae's panel and settings aloud, but not the programs in the
virtual desktop. To hear those too, run Orca inside the virtual desktop. Its voice comes out of your own speakers, like any other sound there.

First, install Orca on the computer that runs your virtual desktops. This needs administrator rights:

```sh
# Debian and Ubuntu
sudo apt install orca speech-dispatcher espeak-ng

# Red Hat, Rocky and Fedora
sudo dnf install orca speech-dispatcher
```

Then sign in to that computer over SSH with your own account. These commands make Orca start by itself in every new virtual desktop, so that it is already
speaking when you connect:



```sh
mkdir -p ~/.config/autostart
cat > ~/.config/autostart/orca.desktop <<END
[Desktop Entry]
Type=Application
Name=Orca
Exec=orca
END
```

Orca isn't added to virtual desktops that are already running. [Start a new one](/fae/desktops/managing/#starting-and-stopping) to use it.

## Larger text

If text in a virtual desktop is too small to read comfortably, lower its resolution. Everything in it gets larger, and less fits on the screen.

Press <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Comma</kbd> to open Fae's settings, or <kbd>Ctrl</kbd> <kbd>Command</kbd> <kbd>Comma</kbd> on a Mac. The resolution
is at the top:

![The top of the settings, with the list for the resolution marked.](../../../assets/resolution.webp)

**Automatic** matches the size of your window. Choose a smaller size than that, such as 1280 × 720:

![The same spreadsheet in the same window. Its text is larger with 1280 × 720 than with Automatic.](../../../assets/larger.webp)

This doesn't change the panel and the settings. To make those larger, zoom the page if you use a browser. If you use the Fae app, increase the display scale
in the settings of your own computer.
