---
title: Commands
description: Every command of fae, and its options.
sidebar:
  order: 1
tableOfContents:
  maxHeadingLevel: 2
---

<!-- Made by `UPDATE=1 cargo test -p fae-cli documented`. Don't change it here. -->

`fae` without a command opens a window with your recent desktops. `fae server:32` is short for `fae connect server:32`.

Wherever a command takes a desktop, use its name or its display number, such as `work`, `32` or `:32`.

## fae start

Start a desktop, or share one that is open already. It keeps running until you stop it or log out of it. If the display is open already, such as :0 on the computer's own monitor, that desktop is shared.

```sh
fae start [OPTIONS] [DISPLAY] [-- <COMMAND>...]
```

| Argument | Meaning |
| --- | --- |
| `[DISPLAY]` | The display number, such as 32 or :32. Default: the next free one. |
| `--name <NAME>` | What to call it, such as work. |
| `--size <SIZE>` | Width and height in pixels. Default: `1920x1080`. |
| `--gpu <DEVICE>` | The GPU to draw on, such as /dev/dri/renderD128. Default: the first one, or the CPU if there is none. |
| `--port <PORT>` | The port for connections with a link, for UDP and TCP. Default: 8000 plus the display number. |
| `--certificate <FILE>` | A certificate for browsers, as a PEM file with everyone who vouches for it. Without one they warn, because the desktop makes its own. |
| `--key <FILE>` | The certificate's key, as a PEM file. Default: it is in the same file. |
| `--local` | Open no port. Then only this computer and SSH can reach it. |
| `--keep-monitor` | Leave the computer's own monitor, keyboard and mouse on while you use an open desktop from elsewhere. Otherwise the monitor is dark, and the screen is locked when you leave. With Wayland it always stays on. |
| `--app` | The command is one app, which fills the window without a desktop around it. This ends when the app does. |
| `--image <IMAGE>` | Run it in a container from this image, with Podman. The image has the programs, and your files are there too. |
| `[COMMAND]...` | What to run. Default: a desktop that is installed here. |

## fae share

Print a link that lets someone else into a desktop. It has to be opened within a day. The first computer that opens it can come back, and no other can use it.

```sh
fae share [OPTIONS] <PERSON> [DESKTOP]
```

| Argument | Meaning |
| --- | --- |
| `<PERSON>` | Their name, which everyone connected sees. |
| `[DESKTOP]` | Its name, or its display number, such as 32 or :32. Default: your only desktop. |
| `--control` | Let them use the mouse and keyboard, not just watch. They can then do everything that you can, with your files and wherever you are signed in. |
| `--browser` | Print a link that opens in a browser, where nothing has to be installed. |

## fae url

Print a link for opening a desktop yourself, without SSH. Open it within a day. That computer can then come back whenever you like, and no other can use the link. It lets its user do everything, so don't pass it on.

```sh
fae url [OPTIONS] [DESKTOP]
```

| Argument | Meaning |
| --- | --- |
| `[DESKTOP]` | Its name, or its display number, such as 32 or :32. Default: your only desktop. |
| `--browser` | Print one that opens in a browser, where nothing has to be installed. |

## fae people

Show who is connected to a desktop, change what they may do, or end their connection.

```sh
fae people [OPTIONS] [DESKTOP]
```

| Argument | Meaning |
| --- | --- |
| `[DESKTOP]` | Its name, or its display number, such as 32 or :32. Default: your only desktop. |
| `--control <PERSON>` | Let someone use the mouse and keyboard, given by name or number. They can then do everything that you can, with your files and wherever you are signed in. |
| `--watch <PERSON>` | Let someone only watch. |
| `--remove <PERSON>` | End someone's connection. Their link doesn't let them come back. |

## fae password

Set a password for connecting to a desktop without SSH. Whoever uses it can watch. It works until the desktop ends, or until you change it. People who are connected then stay, but need the new one to come back.

```sh
fae password [OPTIONS] [DESKTOP]
```

| Argument | Meaning |
| --- | --- |
| `[DESKTOP]` | Its name, or its display number, such as 32 or :32. Default: your only desktop. |
| `--remove` | Remove the password. |
| `--control` | Let everyone who uses it have the mouse and keyboard too. They can then do everything that you can, with your files and wherever you are signed in. |

## fae list

List your desktops on this computer.

```sh
fae list [OPTIONS]
```

| Argument | Meaning |
| --- | --- |
| `--json` | Print the list as JSON. |

## fae stop

End a desktop and the apps in it. A desktop that was open before Fae shared it stays open, and is only not shared any more.

```sh
fae stop [DESKTOP]
```

| Argument | Meaning |
| --- | --- |
| `[DESKTOP]` | Its name, or its display number, such as 32 or :32. Default: your only desktop. |

## fae channel

Connect a program in the desktop to one on the computer of someone who is connected. They connect with `fae connect --channel NAME=COMMAND`. The input of `fae channel` goes to that command, and `fae channel` prints what the command writes.

```sh
fae channel <NAME> [DESKTOP]
```

| Argument | Meaning |
| --- | --- |
| `<NAME>` | The channel's name, such as notes. |
| `[DESKTOP]` | The desktop's name, or its display number, such as 32 or :32. Default: the one that this runs in. |

## fae connect

Show a desktop in a window.

```sh
fae connect [OPTIONS] [DESKTOP]
```

| Argument | Meaning |
| --- | --- |
| `[DESKTOP]` | Its name or number, such as work or 32. For one on another computer, put what you would give to ssh in front, such as server:32. A link from `fae url` works too, and so does fae://server:8032 if the desktop has a password. fae://me@server signs in to the managed service there, and fae://me@server/work opens one of several desktops. Default: your only desktop. |
| `--less-data` | Send less data over a slow connection: thin colored lines and small colored text look less sharp, and still pictures are close to the original but not exact. |
| `--limit <MBIT/S>` | Never use more than this many megabits per second for the picture. |
| `--channel <NAME=COMMAND>` | Connect programs in the desktop with a program on this computer, such as notes=my-program. In the desktop, `fae channel notes` gets what my-program prints, and my-program what is written there. It runs with your rights, so choose one that is careful with what it gets. Can be given several times. |
| `--certificate <FILE>` | Sign in to the managed service with the certificate in this PEM file. |
| `--key <FILE>` | The certificate's key, if another file has it. |
| `--smart-card[=<LIBRARY>]` | Sign in to the managed service with your smart card. If yours isn't found, say which PKCS #11 library knows it. |
| `--kerberos` | Sign in to the managed service with your Kerberos ticket. |
| `--device-certificate <FILE>` | Show the managed service that this computer is managed, with the certificate and key in this PEM file from your device manager. |

## fae run

Run one app on another computer, and show it in a window here. There is no desktop around it. Closing the window closes the app.

```sh
fae run <COMPUTER> <APP>...
```

| Argument | Meaning |
| --- | --- |
| `<COMPUTER>` | What you would give to ssh, such as server or me@server. |
| `<APP>...` | The app, and what to tell it, such as gimp picture.png. |

## fae tunnel

Show a desktop on another computer in your browser, through SSH.

```sh
fae tunnel <DESKTOP>
```

| Argument | Meaning |
| --- | --- |
| `<DESKTOP>` | What you would give to ssh, and then the desktop's name or number, such as server:work or server:32. |

## fae agent

Set up AI agents that people can talk to in the chat of your desktops.

## fae agent add

Add an agent, or change its command. It works with your account and your files.

```sh
fae agent add [OPTIONS] <NAME> -- <COMMAND>...
```

| Argument | Meaning |
| --- | --- |
| `<NAME>` | What people call it in the chat, such as Claude. |
| `--mode <MODE>` | The agent's own name for how it works, such as a mode in which it always asks first. |
| `--desktop <DESKTOP>` | Let it see the desktop, or see and use it. It asks before it uses it for you. One of `see`, `use`. |
| `<COMMAND>...` | A program that speaks the Agent Client Protocol. |

## fae agent remove

Remove an agent from all your desktops.

```sh
fae agent remove <NAME>
```

| Argument | Meaning |
| --- | --- |
| `<NAME>` | . |

## fae agent list

Show your agents and their commands.

```sh
fae agent list
```

## fae profile

Look at the files that follow you between servers, and go back to how they were.

## fae profile versions

List how your files were before.

```sh
fae profile versions
```

## fae profile back

Make your files as they were in an older version.

```sh
fae profile back <VERSION>
```

## fae policy

Check and test the policies that say who may do what.

## fae policy check

Check a file, or the ones that Fae uses on this computer.

```sh
fae policy check [FILE]
```

| Argument | Meaning |
| --- | --- |
| `[FILE]` | The file. Default: the ones in use. |

## fae policy test

Say whether someone could do something, and which policy decides it.

```sh
fae policy test [OPTIONS] <PERSON> <ACTION>
```

| Argument | Meaning |
| --- | --- |
| `<PERSON>` | Their name: an account on this computer, or anything for a guest. |
| `<ACTION>` | What they want to do. One of `join`, `control`, `clipboardCopyOut`, `clipboardPasteIn`, `fileUpload`, `fileDownload`, `draw`, `chat`, `whiteboard`, `listen`, `speak`, `joinCall`, `showCamera`, `print`, `film`, `identify`, `connectDevice`, `useChannel`, `askAgent`, `captureScreen`, `record`, `watchRecordings`, `skipWatermark`, `skipHiddenWatermark`, `observe`, `manage`, `start`. |
| `--role <ROLE>` | Their part in the desktop. Only the owner has an account. Default: `owner`. One of `owner`, `control`, `watching`, `agent`. |
| `--group <GROUP>` | A group that the account is in. Can be given several times. Default: your own groups, if you test your own account. |
| `--address <ADDRESS>` | Where they connect from. Default: the same computer. |
| `--managed` | Their computer is managed. |
| `--bytes <BYTES>` | How much they copy. Default: `1`. |
| `--kind <KIND>` | What they copy or paste. Default: `text`. One of `text`, `richText`, `image`. |
| `--path <PATH>` | The file that they copy, such as `/home/zoe/plan.pdf`. |
| `--desktops <COUNT>` | How many desktops the computer already has, for `start`. Default: `0`. |
| `--own-desktops <COUNT>` | How many of them are theirs. Default: `0`. |
| `--pool <POOL>` | The kind of desktop that they start. |
| `--file <FILE>` | Test this file instead of the ones that Fae uses. |

## fae policy default

Print the policies that Fae comes with, as a start for your own.

```sh
fae policy default
```

## fae policy schema

Print what policies can be about, as a Cedar schema.

```sh
fae policy schema
```

## fae watermark

Find out whose hidden watermark is in a picture that someone has passed on.

```sh
fae watermark [OPTIONS] <PICTURE>
```

| Argument | Meaning |
| --- | --- |
| `<PICTURE>` | The picture, as PNG or JPEG. A screenshot works as it is, and so does a part of one. |
| `--screen <WIDTHxHEIGHT>` | The size that the desktop had, such as 1920x1080. A photo needs this, and so does a picture that was made larger or smaller. |
| `--corners <X,Y> <X,Y> <X,Y> <X,Y>` | Where the corners of the desktop are in the picture, in its pixels: the upper left, upper right, lower right and lower left one. Default: the corners of the picture. |
| `--log <LOG>` | The audit log that says who had which watermark. Default: that of your own desktops. |

## fae daemon

Reach all your desktops on this computer at one address, without being an administrator.

## fae daemon start

Start it in the background. The first time, it asks you to choose a password.

```sh
fae daemon start [OPTIONS]
```

| Argument | Meaning |
| --- | --- |
| `--port <PORT>` | The port for other computers. If several people run one on the same computer, each needs another port. Default: `8443`. |
| `--certificate <FILE>` | A certificate for browsers, as a PEM file with everyone who vouches for it. Without one they warn, because the daemon makes its own. |
| `--key <FILE>` | The certificate's key, as a PEM file. Default: it is in the same file. |

## fae daemon status

Show whether it is running, and its address.

```sh
fae daemon status
```

## fae daemon stop

Stop it. Your desktops keep running.

```sh
fae daemon stop
```

## fae daemon password

Change its password. Everyone has to sign in again with the new one. Whoever has a desktop open keeps it until they disconnect.

```sh
fae daemon password
```

## fae service

Give many people desktops on this computer, for administrators.

## fae service setup

Install the service on this computer and start it.

```sh
fae service setup
```

## fae service remove

Stop the service and remove it. Desktops keep running.

```sh
fae service remove
```

## fae service sign-out

Make someone sign in again everywhere. Use it for example after you remove someone at your sign-in provider. Their desktops keep running.

```sh
fae service sign-out <NAME>
```

| Argument | Meaning |
| --- | --- |
| `<NAME>` | Their name at the provider, or their account's. |

## fae service token

Make a token for a program that uses the service's API. A policy decides what the program may do.

```sh
fae service token [OPTIONS] <NAME>
```

| Argument | Meaning |
| --- | --- |
| `<NAME>` | What it is for. Policies know the program by this name. |
| `--remove` | Make the tokens with this name worthless instead. |

## fae service key

Show what servers need to know about this computer, if it is a gateway for them.

```sh
fae service key
```

## fae service trust

Let a gateway sign people in here.

```sh
fae service trust [OPTIONS] <KEY>
```

| Argument | Meaning |
| --- | --- |
| `<KEY>` | What `fae service key` shows on the gateway. |
| `--port <PORT>` | The port of the service on this computer. Default: `443`. |
| `--folder <FOLDER>` | Where the service keeps its own certificate. Default: `/var/lib/fae`. |

## fae service run

Run the part of the service that the network can reach. `fae service setup` starts this through systemd, with an account of its own.

```sh
fae service run [OPTIONS]
```

| Argument | Meaning |
| --- | --- |
| `--port <PORT>` | . Default: `443`. |
| `--certificate <FILE>` | A certificate that browsers trust, with those that vouch for it, as a PEM file. |
| `--key <FILE>` | The certificate's key, as a PEM file. |
| `--folder <FOLDER>` | Where the service keeps its own certificate, which clients remember. Default: `/var/lib/fae`. |

## fae service login

Run the part of the service that signs people in and starts their desktops. `fae service setup` starts this through systemd, as root.

```sh
fae service login [OPTIONS]
```

| Argument | Meaning |
| --- | --- |
| `--folder <FOLDER>` | Where the service keeps its own certificate. Default: `/var/lib/fae`. |

## fae probe

Report what this machine's GPUs can render and encode.

```sh
fae probe [OPTIONS]
```

| Argument | Meaning |
| --- | --- |
| `--json` | Print the report as JSON. |
| `--sessions` | Also count how many videos each GPU can encode at once. This opens as many as the driver allows for a moment, so other programs may fail to start encoding meanwhile. |
