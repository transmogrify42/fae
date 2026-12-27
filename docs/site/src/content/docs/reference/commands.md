---
title: Commands
description: Every command of fae, and its options.
tableOfContents:
  maxHeadingLevel: 2
---

<!-- Made by `UPDATE=1 cargo test -p fae-cli documented`. Don't change it here. -->

In a terminal, you do everything with the command `fae`. This page lists all its commands and options. You get the same text for one command with `--help`, such as `fae start --help`.

`fae` without a command opens the app with the computers that you have connected to before. `fae server:work` is short for `fae connect server:work`.

Many commands need to know which virtual desktop you mean. Use its name or its number, such as `work` or `32`.

## fae start

Start a desktop, or share one that is open already. It keeps running until you stop it or log out of it. If the display is open already, such as :0 on the computer's own monitor, that desktop is shared.

```sh
fae start [OPTIONS] [DESKTOP] [-- <COMMAND>...]
```

| Argument | Meaning |
| --- | --- |
| `[DESKTOP]` | What to call it, such as work or :work, or the display number to use, such as 32 or :32. Default: no name, and the next free number. |
| `--name <NAME>` | What to call it, if you choose the number too. |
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

Print a link that lets you into a desktop from a computer where you can't sign in. Open it within a day. It works once, and says that whoever opens it is you. That computer can then always come back to this desktop, but it can't open any other.

```sh
fae url [OPTIONS] [DESKTOP]
```

| Argument | Meaning |
| --- | --- |
| `[DESKTOP]` | Its name, or its display number, such as 32 or :32. Default: your only desktop. |
| `--for <PERSON>` | Make it for someone else, who is then recognized as this person. They can do what they may do after signing in. |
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

Protect a desktop with a password of its own. Everyone has to enter it when they connect, you too, after they have signed in.

```sh
fae password [OPTIONS] [DESKTOP]
```

| Argument | Meaning |
| --- | --- |
| `[DESKTOP]` | Its name, or its display number, such as 32 or :32. Default: your only desktop. |
| `--remove` | Remove the password. |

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
| `[DESKTOP]` | Its name or number, such as work or 32. For one on another computer, put that computer in front, such as server:32 or me@server:work. A link from `fae url` works too. ssh://me@server:work goes through SSH, and fae://me@server:9443/work to another port. Default: your only desktop. |
| `--less-data` | Send less data over a slow connection: thin colored lines and small colored text look less sharp, and still pictures are close to the original but not exact. |
| `--limit <MBIT/S>` | Never use more than this many megabits per second for the picture. |
| `--channel <NAME=COMMAND>` | Connect programs in the desktop with a program on this computer, such as notes=my-program. In the desktop, `fae channel notes` gets what my-program prints, and my-program what is written there. It runs with your rights, so choose one that is careful with what it gets. Can be given several times. |
| `--certificate <FILE>` | Sign in with the certificate in this PEM file. |
| `--key <FILE>` | The certificate's key, if another file has it. |
| `--smart-card[=<LIBRARY>]` | Sign in with your smart card. If yours isn't found, say which PKCS #11 library knows it. |
| `--kerberos` | Sign in with your Kerberos ticket. |
| `--device-certificate <FILE>` | Show that this computer is managed, with the certificate and key in this PEM file from your device manager. |

## fae run

Run one app on another computer through SSH, and show it in a window here. There is no desktop around it. Closing the window closes the app.

```sh
fae run <COMPUTER> <APP>...
```

| Argument | Meaning |
| --- | --- |
| `<COMPUTER>` | The computer, which this reaches through SSH, such as ssh://me@server. |
| `<APP>...` | The app, and what to tell it, such as gimp picture.png. |

## fae tunnel

Show a desktop on another computer in your browser, through SSH.

```sh
fae tunnel <DESKTOP>
```

| Argument | Meaning |
| --- | --- |
| `<DESKTOP>` | The desktop, such as ssh://me@server:work or ssh://server:32. |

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
| `<ACTION>` | What they want to do. One of `join`, `control`, `clipboardCopyOut`, `clipboardPasteIn`, `fileUpload`, `fileDownload`, `draw`, `chat`, `whiteboard`, `listen`, `speak`, `joinCall`, `showCamera`, `print`, `film`, `identify`, `connectDevice`, `useChannel`, `askAgent`, `captureScreen`, `record`, `watchRecordings`, `skipWatermark`, `skipHiddenWatermark`, `keepClipboardHistory`, `observe`, `manage`, `start`. |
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

## fae allow

Let a person or a group into your desktops. They can watch, unless you add --control. Without a desktop, this is about all of them, also those that you start later.

```sh
fae allow [OPTIONS] <WHO> [DESKTOP]
```

| Argument | Meaning |
| --- | --- |
| `<WHO>` | A person, a group, or guest for everyone who hasn't signed in. |
| `[DESKTOP]` | The desktop's name, or its display number, such as 32 or :32. Default: all of them. |
| `--control` | Let them use the mouse and keyboard, not just watch. They can then do everything that you can, with your files and wherever you are signed in. |

## fae disallow

Stop letting a person or a group in.

```sh
fae disallow <WHO> [DESKTOP]
```

| Argument | Meaning |
| --- | --- |
| `<WHO>` | A person, a group, or guest. |
| `[DESKTOP]` | The desktop's name, or its display number, such as 32 or :32. Default: all of them. |

## fae block

Keep a person or a group out, whatever else lets them in. Their connections end at once.

```sh
fae block <WHO>
```

| Argument | Meaning |
| --- | --- |
| `<WHO>` | A person or a group. |

## fae unblock

Stop blocking a person or a group.

```sh
fae unblock <WHO>
```

| Argument | Meaning |
| --- | --- |
| `<WHO>` | A person or a group. |

## fae user

Add, change, list or remove the people who can sign in.

## fae user list

List everyone whom you have added or allowed, or who has signed in.

```sh
fae user list [OPTIONS]
```

| Argument | Meaning |
| --- | --- |
| `--json` | Print the list as JSON. |

## fae user add

Add someone with a password or an SSH key. People who sign in with OAuth or PKI don't have to be added.

```sh
fae user add [OPTIONS] <NAME>
```

| Argument | Meaning |
| --- | --- |
| `<NAME>` | Their username. |
| `--ssh-key <KEY>` | Their public SSH key, or a file with it. Without this, it asks for a password. |

## fae user password

Change someone's password. Computers where they used the old one have to sign in again.

```sh
fae user password [NAME]
```

| Argument | Meaning |
| --- | --- |
| `[NAME]` | Their username. Default: your own. |

## fae user remove

Remove someone whom you have added.

```sh
fae user remove <NAME>
```

| Argument | Meaning |
| --- | --- |
| `<NAME>` | Their username. |

## fae user sign-out

Make someone sign in again on all their computers.

```sh
fae user sign-out <NAME>
```

| Argument | Meaning |
| --- | --- |
| `<NAME>` | The name that `fae user list` shows. |

## fae group

Put people into groups.

## fae group list

List the groups and who is in them.

```sh
fae group list
```

## fae group add

Put people into a group.

```sh
fae group add <GROUP> <MEMBERS>...
```

| Argument | Meaning |
| --- | --- |
| `<GROUP>` | The group. It is made if it isn't there. |
| `<MEMBERS>...` | People and other groups, also those of your OAuth provider. |

## fae group remove

Take people out of a group, or remove the whole group.

```sh
fae group remove <GROUP> [MEMBERS]...
```

| Argument | Meaning |
| --- | --- |
| `<GROUP>` | The group. |
| `[MEMBERS]...` | Who isn't in it any more. Default: everyone, and the group goes. |

## fae alias

Give one name to several identities of the same person.

## fae alias list

List the aliases.

```sh
fae alias list
```

## fae alias add

Say that these identities are the same person.

```sh
fae alias add <NAME> <IDENTITIES>...
```

| Argument | Meaning |
| --- | --- |
| `<NAME>` | The name that the person then has here. |
| `<IDENTITIES>...` | Such as jeremy@example.com, or "CN=Jeremy,O=Example". |

## fae alias remove

Remove an alias, or only these identities. They are different people again.

```sh
fae alias remove <NAME> [IDENTITIES]...
```

| Argument | Meaning |
| --- | --- |
| `<NAME>` | The alias. |
| `[IDENTITIES]...` | All of them without this. |

## fae auth

Choose how people sign in: OAuth, PKI, passwords or SSH keys.

## fae auth list

Show how people can sign in.

```sh
fae auth list
```

## fae auth add

Add a way to sign in. It asks for what that needs.

```sh
fae auth add [WAY]
```

| Argument | Meaning |
| --- | --- |
| `[WAY]` | Which one. Default: it asks. One of `oauth`, `pki`, `password`, `ssh-key`. |

## fae auth test

Check that a way to sign in works.

```sh
fae auth test [WAY]
```

| Argument | Meaning |
| --- | --- |
| `[WAY]` | Which one. Default: all of them. One of `oauth`, `pki`, `password`, `ssh-key`. |

## fae auth remove

Turn a way to sign in off. With passwords and SSH keys, this removes everyone's.

```sh
fae auth remove <WAY>
```

| Argument | Meaning |
| --- | --- |
| `<WAY>` | Which one. One of `oauth`, `pki`, `password`, `ssh-key`. |

## fae service

Run Fae's service, for yourself or for everyone on this computer.

## fae service start

Start your own service, which needs no administrator. `fae start` does this too. It gives all your desktops one address, and lets browsers start new ones. Each desktop can also be reached without it.

```sh
fae service start [OPTIONS]
```

| Argument | Meaning |
| --- | --- |
| `--port <PORT>` | The port for other computers. It is remembered. If several people run Fae on the same computer, each needs another one. Default: 8443. |
| `--certificate <FILE>` | A certificate for browsers, as a PEM file with everyone who vouches for it. Without one they warn, because Fae makes its own. This is remembered. |
| `--key <FILE>` | The certificate's key, as a PEM file. Default: it is in the same file. |

## fae service status

Show whether your service is running, its address and its fingerprint.

```sh
fae service status
```

## fae service stop

Stop your service. Your desktops keep running.

```sh
fae service stop
```

## fae service setup

Install the service for everyone on this computer, as an administrator. It gives many people desktops, each with their own account.

```sh
fae service setup
```

## fae service remove

Remove the service for everyone. Desktops keep running.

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
