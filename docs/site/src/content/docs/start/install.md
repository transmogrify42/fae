---
title: Installation
description: Install Fae on Linux, macOS and Windows.
---

To run virtual desktops, you need a Linux computer with Fae and a [desktop environment](#desktop-environments). To open them, use the Fae app on Linux, macOS or Windows, or any browser.

| You want to | What to install |
| --- | --- |
| Run virtual desktops | Fae and a desktop environment |
| Open them with the app | Fae |
| Open them in a browser, also on a phone or tablet | Nothing |

The app has a few advantages over a browser. It can use [more of your devices](/fae/desktops/devices/), such as smart cards, and all your monitors in full screen.

:::caution[There is no release yet]
The downloads on this page don't work until the first release. Until then,
[build Fae from source](/fae/development/building/).
:::

## Debian and Ubuntu

For Debian 12, Ubuntu 22.04 and later versions, on x86-64:

```sh
sudo mkdir -p /etc/apt/keyrings
sudo curl -fsSLo /etc/apt/keyrings/fae.asc https://transmogrify42.github.io/fae/fae.asc
sudo curl -fsSLo /etc/apt/sources.list.d/fae.sources https://transmogrify42.github.io/fae/fae.sources
sudo apt update
sudo apt install fae
```

## Red Hat, Rocky and Fedora

For Red Hat Enterprise Linux 8, Rocky Linux 8, Fedora and later versions, on x86-64:

```sh
sudo curl -fsSLo /etc/yum.repos.d/fae.repo https://transmogrify42.github.io/fae/fae.repo
sudo dnf install fae
```

## Linux without administrator rights

If you can't use `sudo`, put Fae into your home folder. You can do everything with it that you need for your own virtual desktops:

```sh
mkdir -p ~/.local/bin
curl -fsSLo ~/.local/bin/fae.new https://github.com/transmogrify42/fae/releases/latest/download/fae
chmod +x ~/.local/bin/fae.new
mv ~/.local/bin/fae.new ~/.local/bin/fae
```

If the command `fae` isn't found, add `~/.local/bin` to your `PATH`. To update Fae, run the same commands again.

To run virtual desktops, the package `xwayland` and a desktop environment also have to be installed. If one of them is missing, `fae start` shows you which. Ask your administrator to install it.

## macOS

For macOS 14.2 and later versions, on Apple silicon and Intel:

1. Download [Fae.dmg](https://github.com/transmogrify42/fae/releases/latest/download/Fae.dmg) and open it.
2. Drag Fae to Applications.

To use the `fae` command in a terminal, link it once:

```sh
sudo mkdir -p /usr/local/bin
sudo ln -s /Applications/Fae.app/Contents/MacOS/fae /usr/local/bin/fae
```

## Windows

For Windows 10 and later versions, on x86-64, download
[Fae.msi](https://github.com/transmogrify42/fae/releases/latest/download/Fae.msi) and open it. You don't need to be an administrator, because Fae is installed only for your own account. To use the `fae` command, open a new terminal.

To install Fae from a script:

```powershell
msiexec /i Fae.msi /qn
```

## Desktop environments

A desktop environment is the part of Linux with the menus, windows and settings. Many servers don't have one. If yours doesn't, Xfce is a good choice, because it is small and fast:

```sh
# Debian and Ubuntu
sudo apt install xfce4

# Red Hat, Rocky and Fedora
sudo dnf install epel-release   # not on Fedora
sudo dnf install xfce4-session xfdesktop xfwm4 xfce4-panel xfce4-terminal
```

GNOME, KDE Plasma and other desktop environments that work with X11 are fine too. On newer systems, such as Ubuntu 26.04, GNOME and KDE Plasma only run on Wayland, which works as well:

```sh
# GNOME on Ubuntu 26.04
sudo apt install ubuntu-session dbus-daemon pipewire wireplumber

# KDE Plasma on Ubuntu 26.04
sudo apt install plasma-desktop plasma-session-wayland dbus-daemon
```

If several are installed, you can choose one when you start a virtual desktop. If one can run on both, it runs on X11.

## Updates

On Linux, new versions of Fae come with the updates of your system. To update only Fae:

```sh
sudo apt update && sudo apt install --only-upgrade fae   # Debian and Ubuntu
sudo dnf upgrade fae                                     # Red Hat, Rocky and Fedora
```

On macOS and Windows, download the new version and install it like the first one.

Your virtual desktops keep running during an update, with the old version. To use the new version in one, end it and start it again. Also restart the service that lets you sign in:

```sh
fae service stop
fae service start
```

On a [shared server](/fae/administration/server/setup/), you don't have to restart anything. People lose their connection for a moment, and get it back without doing anything.

## Uninstalling

On Linux:

```sh
sudo apt remove fae   # Debian and Ubuntu
sudo dnf remove fae   # Red Hat, Rocky and Fedora
```

On macOS, move Fae from Applications to the Trash. On Windows, open **Settings**, then **Apps**, and remove Fae from the list.

Your settings and recordings aren't deleted. Virtual desktops that are open keep running until you end them.
