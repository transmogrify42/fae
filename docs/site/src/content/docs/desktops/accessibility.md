---
title: Accessibility
description: Use a virtual desktop with only a keyboard, with a screen reader or with larger text.
---

If you work with a screen reader, large text or only a keyboard, you can work the same way in a virtual desktop. One thing is different: the programs in it
run on another computer, so the screen reader and the text size of your own computer don't apply to them. You set those up in the virtual desktop instead.

## Keyboard

In your programs, type and use shortcuts as you always do. When you want something from Fae itself, such as sending a file or changing a setting, you need
the toolbar. It's a row of buttons at the top of the window, and it stays hidden while you work so that it doesn't cover your programs:

![A spreadsheet in a virtual desktop. The toolbar is in the middle of the top edge, with Settings, Whiteboard and Files.](../../../assets/toolbar.webp)

To open it without a mouse, press <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Period</kbd>, or <kbd>Ctrl</kbd> <kbd>Command</kbd> <kbd>Period</kbd> on a Mac. A blue outline shows which button you are on:

![Tab moves the blue outline from Settings to Whiteboard, and Space opens the whiteboard.](../../../assets/keyboard.webp)

When you are done, press <kbd>Escape</kbd>, and you are back in the program that you were using.

:::tip
If you only want to change a setting, you can skip the toolbar. <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Comma</kbd> opens the settings directly, or <kbd>Ctrl</kbd> <kbd>Command</kbd> <kbd>Comma</kbd> on a Mac.
You can find the rest under [Keyboard shortcuts](/fae/reference/shortcuts/).
:::

## Screen reader

You'll use two screen readers side by side. The one on your own computer, such as NVDA or VoiceOver, reads Fae's toolbar and settings. For the menus, documents
and windows inside the virtual desktop, use Orca, the screen reader that comes with most Linux systems. You hear it through your own speakers or headphones.

Orca has to be installed on the computer that runs your virtual desktops. If someone else looks after that computer, send them this:

```sh
# Debian and Ubuntu
sudo apt install orca speech-dispatcher espeak-ng

# Red Hat, Rocky and Fedora
sudo dnf install orca speech-dispatcher
```

Next, make Orca start together with your virtual desktops, so that it's already speaking when you connect and you never have to look for it on the screen.
Sign in to that computer over SSH and run this once:

```sh
mkdir -p ~/.config/autostart
cat > ~/.config/autostart/orca.desktop <<END
[Desktop Entry]
Type=Application
Name=Orca
Exec=orca
END
```

From now on, every virtual desktop that you [start](/fae/desktops/managing/#starting-and-stopping) has Orca in it. One that is already running doesn't, so save
your work there and start a new one.

If you connect and hear nothing, see [There is no sound](/fae/troubleshooting/#there-is-no-sound).

## Larger text

A virtual desktop is normally as large as your window. That gives you a lot of room on a big monitor, but it can also make menus and text tiny. Choose a lower
resolution, and everything in the virtual desktop gets larger:

![The same spreadsheet in the same window. Its text is larger with 1280 × 720 than with Automatic.](../../../assets/larger.webp)

Open the settings with <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Comma</kbd>, or <kbd>Ctrl</kbd> <kbd>Command</kbd> <kbd>Comma</kbd> on a Mac. **Resolution** is at the top:

![The top of the settings, with the list for the resolution marked.](../../../assets/resolution.webp)

Start with 1280 × 720, and try the others until the text is comfortable to read. The lower the resolution, the larger the text, but the less fits on the screen.
Choose **Automatic** to go back.

:::tip
If the text is only too small in one program, try that program's own zoom first. You keep the room for everything else.
:::

Fae's toolbar and settings don't change with the resolution. To make those larger, zoom the page in your browser, or increase the display scale of your own
computer if you use the Fae app.
