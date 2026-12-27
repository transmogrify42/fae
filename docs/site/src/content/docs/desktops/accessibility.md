---
title: Accessibility
description: Use a virtual desktop with only a keyboard, with a screen reader or with larger text.
---

## Keyboard

To use Fae without a mouse, open its panel with the keyboard. The panel is a small bar at the top of the window, with Fae's settings, file transfer and
other controls:

![A spreadsheet in a virtual desktop. The panel is a small bar in the middle of the top edge, with Settings, Whiteboard and Files.](../../../assets/panel-place.webp)

1. Press <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Period</kbd>, or <kbd>Ctrl</kbd> <kbd>Command</kbd> <kbd>Period</kbd> on a Mac. The panel opens, with a blue outline around the first button.
2. Press <kbd>Tab</kbd> until the outline is around the button that you want, and then <kbd>Space</kbd>:

   ![Tab moves the blue outline from Settings to Whiteboard, and Space opens the whiteboard.](../../../assets/keyboard.webp)

3. Press <kbd>Escape</kbd> to go back to your programs.

For full screen and more, see [Keyboard shortcuts](/fae/reference/shortcuts/).

## Screen reader

To hear the programs in a virtual desktop read aloud, run the screen reader Orca in it. You hear it through your own speakers. Keep using your own screen
reader, such as NVDA or VoiceOver, for Fae's panel and settings.

1. Install Orca on the computer that runs your virtual desktops. If you aren't its administrator, ask them to do this.

   ```sh
   # Debian and Ubuntu
   sudo apt install orca speech-dispatcher espeak-ng

   # Red Hat, Rocky and Fedora
   sudo dnf install orca speech-dispatcher
   ```

2. Sign in to that computer over SSH with your own account, and make Orca start with every new virtual desktop:

   ```sh
   mkdir -p ~/.config/autostart
   cat > ~/.config/autostart/orca.desktop <<END
   [Desktop Entry]
   Type=Application
   Name=Orca
   Exec=orca
   END
   ```

3. [Start a new virtual desktop](/fae/desktops/managing/#starting-and-stopping) and connect to it. Orca isn't added to those that are already running.

If you hear nothing, see [Troubleshooting](/fae/troubleshooting/#there-is-no-sound).

## Larger text

To make everything in a virtual desktop larger, lower its resolution. Less fits on the screen then.

1. Press <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Comma</kbd> to open Fae's settings, or <kbd>Ctrl</kbd> <kbd>Command</kbd> <kbd>Comma</kbd> on a Mac.
2. Under **Resolution**, choose a size that is smaller than your window, such as 1280 × 720:

   ![The top of the settings, with the list for the resolution marked.](../../../assets/resolution.webp)

The text is larger right away:

![The same spreadsheet in the same window. Its text is larger with 1280 × 720 than with Automatic.](../../../assets/larger.webp)

To go back, choose **Automatic**.

Fae's panel and settings stay the same size. To make them larger too, zoom the page in your browser. In the Fae app, increase the display scale in the settings
of your own computer.
