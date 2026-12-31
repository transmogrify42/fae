---
title: Troubleshooting
description: What to do if you can't connect, the picture is slow, or something doesn't start.
---

Find your problem in the headings below. If the problem is on the server, this command can help too. It checks whether anything is missing, such as a driver for the GPU:

```sh
fae probe
```

If you can't solve the problem, [report it on GitHub](https://github.com/transmogrify42/fae/issues), and include what `fae probe` shows.

## You can't connect

### The server doesn't respond

The firewall of the server probably blocks the connection. Which port you have to open depends on how you connect:

| You connect with | Port |
| --- | --- |
| A number, such as `fae server:32` | 8000 plus the number, here 8032 |
| A name, such as `fae server:work`, or the [list of your virtual desktops](/fae/desktops/managing/#listing-virtual-desktops) | 8443 |
| The address of a [shared server](/fae/administration/server/setup/) | 443 |

Open the port for both UDP and TCP. On Red Hat, Rocky and Fedora:

```sh
sudo firewall-cmd --permanent --add-port=8443/udp --add-port=8443/tcp
sudo firewall-cmd --reload
```

On Ubuntu:

```sh
sudo ufw allow 8443
```

Servers in the cloud often have a second firewall, for example a security group on Amazon EC2. Open the port in the settings of your cloud provider too.

### You can't open a port

If you can reach the server with SSH, you can connect through SSH instead, and don't need another port. Put `ssh://` in front of the address:

```sh
fae ssh://zoe@server:32
```

To do the same with a browser, run this command on your own computer, and open the address that it shows:

```sh
fae tunnel ssh://zoe@server:32
```

### The server's name isn't found

A link contains the name of the server, but your computer may not know this name. Replace it in the link with the server's IP address, or with another name that works for you.

### The server is asleep

The app can wake a computer that you have connected to before. For this, turn on Wake-on-LAN in the settings of that computer, usually in its firmware. It works only if both computers are in the same local network, and not from a browser.

### A link doesn't work any more

You have to open a link within a day, and then you can use it only on the same computer. Create a new one with `fae url` for yourself, or with `fae share` for someone else.

### The browser shows a warning

Browsers don't know the certificate that Fae creates for your server. If it is your own server, you can continue. To get rid of the warning, [install a certificate that browsers trust](/fae/administration/server/certificates/).

### Your virtual desktops aren't listed after a restart

A restart of the server ends all virtual desktops. The list is back as soon as you start a new one with `fae start`. If you want to be able to connect right after a restart, run `crontab -e` on the server and add this line, with the full path to `fae`:

```text
@reboot $HOME/.local/bin/fae service start
```

### Another program uses port 8443

If several people use Fae on the same server without a [shared server](/fae/administration/server/setup/), only one of them can have port 8443. Choose another port, and add it to the address when you connect:

```sh
fae service start --port 9443
fae connect fae://server:9443/work
```

## The picture is slow or blurry

First find out whether the network or the server is too slow. Open the settings. In the app, choose **Connection** there:

![In the settings, Speed limit uses only part of the line, Use less data sends much less, and a box shows what makes the picture slow, with the delay, frame rate and speed.](../../assets/network-settings.webp)

**If your connection is too slow,** turn on **Use less data**. Colored text and thin lines look a little softer, but the picture needs much less data. If other people in your home or office need the same line, set a **Speed limit**. Both change only your own picture.

You can also turn these on when you connect:

```sh
fae connect server:work --less-data
# At most 5 megabits per second
fae connect server:work --limit 5
```

**If the server is too slow,** close programs that you don't need, or [use its GPU](/fae/administration/server/gpu-drivers/). The box shows **CPU** if the GPU isn't used.

**If your network loses data and blocks UDP,** a different setting for TCP can help. Run this on the server:

```sh
sudo modprobe tcp_bbr
sudo sysctl net.ipv4.tcp_allowed_congestion_control="reno cubic bbr"
```

## A virtual desktop doesn't start

- **No desktop environment is installed.** [Install one](/fae/start/install/#desktop-environments), or start only a program, such as `fae start -- xterm`.
- **GNOME on X11 doesn't start.** It needs a session of its own on the server, which signing in with SSH creates. Changing to another user with `sudo` or `su` doesn't create one.

## The GPU isn't used

Run `fae probe` on the server to see the reason. Usually the [driver](/fae/administration/server/gpu-drivers/) is missing.

## Virtual desktops end when you sign out

Some servers end all your programs when you sign out of SSH. An administrator can turn this off for you. Replace `zoe` with your username:

```sh
sudo loginctl enable-linger zoe
```

## There is no sound

In a browser, click into the virtual desktop. Browsers don't play sound before the first click.

If only one program is silent, it may not support PulseAudio, which virtual desktops use for sound. For programs that use ALSA, install the PulseAudio plugin for ALSA on the server.

## A program doesn't open in the virtual desktop

If you start a program from a terminal outside the virtual desktop, for example over SSH, it doesn't know where to open. Add the number of your virtual desktop:

```sh
DISPLAY=:32 xterm
```

For this, `xauth` has to be installed on the server.

If VS Code or another program closes at once, there may be no file watchers left. Linux gives each person 128 for all their programs, and one GNOME desktop takes about 40. Stop a virtual desktop that you don't need, and start the program again:

```sh
fae list
fae stop :32
```

Fae doesn't need root for this. If you want many desktops at once, an administrator can raise the limit `fs.inotify.max_user_instances`. Fae's packages set it to 1024.

## Your profile picture is missing

Save a picture with the name `.face` in your home folder on the server, or add one to your account at your sign-in provider. People who connect with a link always have initials instead.
