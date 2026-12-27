---
title: Troubleshooting
description: Solve problems with starting a virtual desktop, connecting to it, slow pictures and sound.
---

Run `fae probe` on the computer with the virtual desktop. It shows what is missing there, such as a driver for the GPU.

If nothing on this page helps, [report the problem](https://github.com/transmogrify42/fae/issues).

## You can't connect

### The server doesn't respond

Open these ports in the server's firewall, for both UDP and TCP:

| Port | What for |
| --- | --- |
| 8000 plus the virtual desktop's number, such as 8032 for desktop 32 | To open a virtual desktop by its number |
| 8443 | To [list all your virtual desktops](/fae/desktops/managing/#listing-virtual-desktops), to open one by its name, and to sign in with OAuth |
| 443 | For a [shared server](/fae/administration/server/setup/), which needs no other |

On Red Hat, Rocky and Fedora, this opens one of them:

```sh
sudo firewall-cmd --permanent --add-port=8032/udp --add-port=8032/tcp
sudo firewall-cmd --reload
```

On Ubuntu:

```sh
sudo ufw allow 8032
```

Servers in the cloud often have a second firewall in the provider's console, such as a security group. The same ports have to be open there.

### Only SSH gets through

If you can't change the firewall but can reach the server with `ssh`, put `ssh://` in front of the address. Everything then goes through SSH, and you
sign in as you do there. Names from your `~/.ssh/config` work too:

```sh
fae ssh://zoe@server:32
```

To use a browser this way, run this on your own computer and open the address that it prints:

```sh
fae tunnel ssh://zoe@server:32
```

### The server's name isn't found

In the link, replace the server's name with a name or an address that your computer can reach.

### A link doesn't work any more

Make a new one with `fae url` for yourself, or with `fae share` for someone else. A link has to be opened within a day, and then works only on the computer that opened
it first.

### The browser shows a warning

If it is your own server, you can continue. To get rid of the warning, [install a certificate that browsers trust](/fae/administration/server/certificates/).

### Another program uses port 8443

This happens if someone else on the same computer uses Fae too. Choose another port, and add it to the address when you connect:

```sh
fae service start --port 9443
fae connect fae://server:9443/work
```

## The picture is slow or blurry

Open the settings and choose **Connection**. There you see the delay, the speed, and what makes the picture slow:

![The settings, with the delay, frame rate and speed of the connection.](../../assets/network.webp)

If it is the **network**, two settings there help. They change only your own picture. **Use less data** makes colored text and fine lines a little
softer, and needs much less. **Speed limit** leaves something for others on the same line. You can also set them when you connect:

```sh
fae connect server:32 --less-data
fae connect server:32 --limit 5     # megabits per second
```

If the network loses data and only TCP gets through, this can make the picture faster. Run it on the server:

```sh
sudo modprobe tcp_bbr
sudo sysctl net.ipv4.tcp_allowed_congestion_control="reno cubic bbr"
```

If it is the **server**, close programs there, or [use its GPU](/fae/administration/server/gpu-drivers/).

## A virtual desktop doesn't start

- **There is no desktop environment.** [Install one](/fae/start/install/#desktop-environments), or name a program, such as
  `fae start -- xterm`.
- **GNOME doesn't start.** It needs a proper login. Sign in with SSH as the user who starts the virtual desktop, and don't use `sudo` or `su`.
- **It uses the CPU although there is a GPU.** `fae probe` shows why. It is usually the [driver](/fae/administration/server/gpu-drivers/).

## Virtual desktops end when you sign out

Some computers end all your programs when you sign out. Ask an administrator to run this with your username:

```sh
sudo loginctl enable-linger zoe
```

## There is no sound

In a browser, click into the virtual desktop first. There is no sound before that.

If only one program is silent, it probably supports only PipeWire or only ALSA, while Fae's virtual desktops have PulseAudio. For ALSA, install its PulseAudio
plugin on the server.

## A program doesn't open

To start a program from another terminal, such as over SSH, give it the number of the virtual desktop:

```sh
DISPLAY=:32 xterm
```

This works only for your own virtual desktops, and needs `xauth` on the server.

## Your profile picture is missing

Save a picture as `~/.face` on the server, or add one to your account at your sign-in provider. People who come with a link always have initials.
