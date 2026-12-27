---
title: Troubleshooting
description: Solve problems with starting a virtual desktop, connecting to it, slow pictures and sound.
---

This page helps when something doesn't work: you can't connect, the picture is slow, a virtual desktop doesn't start, or there is no sound. Each section begins with what
you see, and then says what the cause may be and how to fix it.

If your problem isn't here, run `fae probe` on the computer with the virtual desktop. It shows what Fae finds there, such as GPUs. You can also
[report the problem](https://github.com/transmogrify42/fae/issues).

## You can't connect

### The server doesn't respond

The server's firewall is probably closed. Fae needs these ports, for both UDP and TCP:

| Port | What for |
| --- | --- |
| 8000 plus the virtual desktop's number, such as 8032 for desktop 32 | To open a virtual desktop by its number |
| 8443 | To [list all your virtual desktops](/fae/desktops/managing/#listing-your-virtual-desktops), to open one by its name, and to sign in with OAuth |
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

Links have the name that the server has for itself. Your computer may not know it. Replace it in the link with a name or an address that you can reach.

### A link doesn't work any more

A link has to be opened within a day, and then works only on the computer that opened it first. Make a new one with `fae url` for yourself, or with
`fae share` for someone else.

### The browser shows a warning

Fae has made the server's certificate by itself, and browsers don't know it. You can continue, or
[give Fae one that they trust](/fae/administration/server/certificates/).

## The picture is slow or blurry

Open the settings and choose **Connection**. It shows the delay and the speed, and says what holds the picture back.

If it is the **network**, two settings there help. They change only your own picture. **Use less data** makes colored text and fine lines a little
softer, and needs much less. **Speed limit** leaves something for others on the same line. You can also set them when you connect:

```sh
fae connect server:32 --less-data
fae connect server:32 --limit 5     # megabits per second
```

If data gets lost on the way and you connect through TCP, the server can help by letting programs use BBR:

```sh
sudo modprobe tcp_bbr
sudo sysctl net.ipv4.tcp_allowed_congestion_control="reno cubic bbr"
```

If it is the **server**, close programs there, or check that Fae [uses its GPU](/fae/administration/server/gpu-drivers/).

## A virtual desktop doesn't start

- **Fae finds no desktop environment.** [Install one](/fae/start/install/#desktop-environments), or name a program, such as
  `fae start -- xterm`.
- **GNOME doesn't start.** It needs a proper login. Sign in with SSH as the user who starts the virtual desktop, and don't use `sudo` or `su`.
- **It uses the CPU although there is a GPU.** `fae probe` says why. It is usually the [driver](/fae/administration/server/gpu-drivers/).

## There is no sound

In a browser, click into the virtual desktop first. Browsers don't play anything before that.

If only one program is silent, it probably supports only PipeWire or only ALSA, while Fae's virtual desktops have PulseAudio. For ALSA, install its PulseAudio
plugin on the server.

## A program doesn't open

If you start a program in another terminal, over SSH for example, it doesn't know about the virtual desktop. Tell it the number:

```sh
DISPLAY=:32 xterm
```

This works only for your own virtual desktops, and needs `xauth` on the server.

## Your profile picture is missing

Fae shows the picture from your sign-in provider, or the one that your account has on the login screen, such as `~/.face`. Without either, and for
people with a link, it shows initials.
