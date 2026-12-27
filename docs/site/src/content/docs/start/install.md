---
title: Installation
description: Install Fae on Linux, macOS and Windows.
---

Install Fae on the computer that runs your virtual desktops, and on every computer that you want to open them from. It is the same package for both, because it has the
server and the app. To open a virtual desktop in a browser, you don't have to install anything on that side.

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

Fae is a single program, and works from your own folder:

```sh
mkdir -p ~/.local/bin
curl -fsSLo ~/.local/bin/fae.new https://github.com/transmogrify42/fae/releases/latest/download/fae
chmod +x ~/.local/bin/fae.new
mv ~/.local/bin/fae.new ~/.local/bin/fae
```

If your terminal doesn't find `fae`, add `~/.local/bin` to your `PATH`. To update, run the same commands again.
Virtual desktops keep running.

To connect to other computers, you need nothing else. To run virtual desktops on this one, it also needs Xwayland and a desktop environment.
Red Hat Enterprise Linux 8 and Rocky Linux 8 have both if they were installed with a graphical interface. If they are missing, ask
your administrator to install them. `fae start` says what is missing.

## macOS

For macOS 12 and later versions, on Apple silicon and Intel:

1. Download [Fae.dmg](https://github.com/transmogrify42/fae/releases/latest/download/Fae.dmg) and open it.
2. Drag Fae to Applications.

To use the `fae` command in a terminal, link it once:

```sh
sudo mkdir -p /usr/local/bin
sudo ln -s /Applications/Fae.app/Contents/MacOS/fae /usr/local/bin/fae
```

## Windows

For Windows 10 and later versions, on x86-64, download
[Fae.msi](https://github.com/transmogrify42/fae/releases/latest/download/Fae.msi) and open it. It installs Fae for you alone, so you
don't need an administrator. The `fae` command works in every terminal that you open after that.

To install it from a script:

```powershell
msiexec /i Fae.msi /qn
```

## Desktop environments

A computer that runs virtual desktops needs Xwayland, which comes with the package, and a desktop environment that works with X11.
Xfce is a good choice for a server:

```sh
sudo apt install xfce4                     # Debian and Ubuntu
sudo dnf install epel-release              # Red Hat and Rocky, for the next line
sudo dnf install xfce4-session xfdesktop xfwm4 xfce4-panel xfce4-terminal
```

GNOME, KDE Plasma and others work too. The app alone needs no desktop environment.

## Updates

On macOS and Windows, download the new version and install it in the same way. On Linux, updates arrive with those of your system:

```sh
sudo apt update && sudo apt install --only-upgrade fae   # Debian and Ubuntu
sudo dnf upgrade fae                                     # Red Hat, Rocky and Fedora
```

Open virtual desktops keep running during an update. They use the new version after you end them and start them again. On a
[shared server](/fae/administration/server/setup/), the service restarts, and connections come back on their own.

## Uninstalling

On macOS, move Fae from Applications to the Trash. On Windows, remove it in **Settings**, **Apps**. On Linux:

```sh
sudo apt remove fae   # Debian and Ubuntu
sudo dnf remove fae   # Red Hat, Rocky and Fedora
```

Settings, recordings and open virtual desktops stay.
