---
title: Installation
description: Install, update and remove Fae on Linux, macOS and Windows.
---

Virtual desktops run on Linux and open in the Fae app or in a browser. This page describes how to install Fae on Linux, macOS and Windows, how to add a desktop environment, and how to update and remove Fae.

:::caution[There is no release yet]
The downloads on this page don't work until the first release. Until then,
[build Fae from source](/fae/development/building/).
:::

## Debian and Ubuntu

The package supports Debian 12, Ubuntu 22.04 and later versions on x86-64. It includes the server and the app:

```sh
sudo mkdir -p /etc/apt/keyrings
sudo curl -fsSLo /etc/apt/keyrings/fae.asc https://transmogrify42.github.io/fae/fae.asc
sudo curl -fsSLo /etc/apt/sources.list.d/fae.sources https://transmogrify42.github.io/fae/fae.sources
sudo apt update
sudo apt install fae
```

## Red Hat, Rocky and Fedora

The package supports Red Hat Enterprise Linux 8, Rocky Linux 8, Fedora and later versions on x86-64. It includes the server and the app:

```sh
sudo curl -fsSLo /etc/yum.repos.d/fae.repo https://transmogrify42.github.io/fae/fae.repo
sudo dnf install fae
```

## Linux without administrator rights

Fae is a single file and also runs from the home folder:

```sh
mkdir -p ~/.local/bin
curl -fsSLo ~/.local/bin/fae.new https://github.com/transmogrify42/fae/releases/latest/download/fae
chmod +x ~/.local/bin/fae.new
mv ~/.local/bin/fae.new ~/.local/bin/fae
```

If the command `fae` isn't found, add `~/.local/bin` to `PATH`.

Virtual desktops also need the package `xwayland` and a desktop environment, which only an administrator can install. `fae start` reports what is missing.

## Desktop environments

A virtual desktop shows the desktop environment that is installed on the server. Servers often come without one. Xfce is recommended because it uses little memory and runs well without a GPU. If several are installed, the first `fae start` asks which one to use.

### Xfce

On Debian and Ubuntu:

```sh
sudo apt install xfce4
```

On Red Hat and Rocky, the packages come from EPEL. Fedora doesn't need the first line:

```sh
sudo dnf install epel-release
sudo dnf install xfce4-session xfdesktop xfwm4 xfce4-panel xfce4-terminal
```

### GNOME

On Ubuntu 26.04:

```sh
sudo apt install ubuntu-session dbus-daemon pipewire wireplumber
```

### KDE Plasma

On Ubuntu 26.04:

```sh
sudo apt install plasma-desktop plasma-session-wayland dbus-daemon
```

[Compatibility](/fae/reference/compatibility/#desktop-environments) lists the tested versions of each desktop environment and their limits.

## macOS

The app supports macOS 14.2 and later versions on Apple silicon and Intel.

1. Download [Fae.dmg](https://github.com/transmogrify42/fae/releases/latest/download/Fae.dmg) and open it.
2. Drag Fae to Applications.

To use the `fae` command in a terminal, link it once:

```sh
sudo mkdir -p /usr/local/bin
sudo ln -s /Applications/Fae.app/Contents/MacOS/fae /usr/local/bin/fae
```

## Windows

The app supports Windows 10 and later versions on x86-64. Download [Fae.msi](https://github.com/transmogrify42/fae/releases/latest/download/Fae.msi) and open it. Administrator rights aren't needed, because Fae is installed for the current account only. The `fae` command works in terminals opened after the installation.

To install Fae from a script:

```powershell
msiexec /i Fae.msi /qn
```

## Updates

On Linux, Fae is updated together with the system. To update only Fae:

```sh
sudo apt update && sudo apt install --only-upgrade fae   # Debian and Ubuntu
sudo dnf upgrade fae                                     # Red Hat, Rocky and Fedora
```

On macOS, on Windows and in the home folder, install the new version over the old one.

Running virtual desktops stay open during an update and keep using the old version until they are stopped and started again. The service that handles signing in has to be restarted:

```sh
fae service stop
fae service start
```

On a [shared server](/fae/administration/server/setup/), the service restarts by itself. Connections drop for a moment and then resume.

## Uninstalling

On Linux:

```sh
sudo apt remove fae   # Debian and Ubuntu
sudo dnf remove fae   # Red Hat, Rocky and Fedora
```

If Fae was installed in the home folder, delete `~/.local/bin/fae`. On macOS, move Fae from Applications to the Trash. On Windows, open **Settings**, then **Apps**, and remove Fae from the list.

Settings and recordings are kept. Running virtual desktops stay open until they are stopped.
