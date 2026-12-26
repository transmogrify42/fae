---
title: Policies
description: Decide who may connect, control, copy, print, record and more.
sidebar:
  order: 3
---

You need no policy to [let people in](/fae/use/people/). Policies are for finer rules, and nothing that someone allows gets past
an administrator's. They apply to a desktop's owner too.

Policies are written in [Cedar](https://www.cedarpolicy.com). There are two files:

| File | Who writes it |
| --- | --- |
| `/etc/fae/policy.cedar` | Administrators. It replaces the built-in policies |
| `~/.config/fae/policy.cedar` | The desktop's owner. It can only forbid more |

Changes apply within seconds, also to people who are connected.

## Start from the defaults

```sh
fae policy default | sudo tee /etc/fae/policy.cedar
```

By default, the owner can do everything. Guests can watch, listen, draw, chat, use the whiteboard and join calls. With control,
they can also use the mouse and keyboard. They can't copy, transfer files or print.

## Actions

A policy permits or forbids actions. Without a policy that permits an action, it isn't allowed.

| Action | What it allows | By default |
| --- | --- | --- |
| `start` | Start a desktop on a managed server | Everyone who can sign in |
| `join` | Connect and see the desktop | Whoever the owner lets in |
| `control` | Use the mouse and keyboard | Everyone with control |
| `clipboardCopyOut` | Copy from the desktop | The owner |
| `clipboardPasteIn` | Paste into the desktop | The owner |
| `fileDownload` | Download files | The owner |
| `fileUpload` | Upload files | The owner |
| `print` | Print on the person's own printer | The owner |
| `listen` | Hear the desktop's sound | Everyone |
| `speak` | Use a microphone in the desktop's apps | The owner |
| `film` | Use a camera in the desktop's apps | The owner |
| `identify` | Use smart cards and security keys in the desktop | The owner |
| `connectDevice` | Use devices such as serial ports in the desktop | The owner |
| `useChannel` | [Connect programs](/fae/use/devices/) on both computers with each other | The owner |
| `draw` | Draw over the desktop | Everyone |
| `chat` | Read and write in the chat | Everyone |
| `whiteboard` | See and use the whiteboard | Everyone |
| `joinCall` | Join the call | Everyone |
| `showCamera` | Show the camera in the call | Everyone |
| `askAgent` | Ask [AI agents](/fae/use/agents/), and answer their questions | Everyone with control |
| `record` | [Record](/fae/servers/recordings/) the desktop, and turn on time travel | The owner |
| `watchRecordings` | Watch and search recordings | The owner |
| `captureScreen` | Connect with an app that lets other programs capture its window | Everyone |
| `skipWatermark` | See the picture without a [watermark](/fae/servers/watermarks/) | Everyone |
| `skipHiddenWatermark` | See the picture without a hidden watermark | Everyone |
| `observe` | See all servers and desktops in [the console](/fae/servers/console/) | Nobody |
| `manage` | End desktops, send messages and sign people out in the console | Nobody |
| `administer` | Change users, groups and the ways to sign in | Nobody |

Only the app on Windows can keep other programs from capturing its window. If you forbid `captureScreen` for someone, they can't
connect with anything else.

## Examples

Limit the number of desktops on a server. People read the message:

```cedar
@message("All desktops are taken. Try again later.")
forbid (principal, action == Fae::Action::"start", resource)
when { context.desktopsOnComputer >= 10 };
```

Keep large files and one folder on the server:

```cedar
forbid (principal, action == Fae::Action::"fileDownload", resource)
when {
  context.sizeBytes > 100000000 ||
  context has file && context.file.path like "/srv/secret/*"
};
```

Let everyone with control record:

```cedar
@id("participants-record")
permit (principal, action == Fae::Action::"record", resource)
when { context.role == "control" };
```

Turn off cameras in calls, but keep the voices:

```cedar
forbid (principal, action == Fae::Action::"showCamera", resource);
```

Keep AI agents away from the mouse and keyboard. For a single agent, write `principal == Fae::Agent::"Claude"`:

```cedar
forbid (principal is Fae::Agent, action == Fae::Action::"control", resource);
```

Turn off [one-time links](/fae/use/connecting/#with-a-one-time-link):

```cedar
forbid (principal, action == Fae::Action::"join", resource)
when { context.oneTimeLink };
```

## Check and test

```sh
fae policy check my.cedar
fae policy test Zoe control --role control --address 10.1.2.3
fae policy test Zoe fileDownload --role owner --path /home/zoe/plan.pdf --bytes 5000
```

`fae policy test` says whether something is allowed, and which policy decides it. `fae policy schema` lists every action and
everything that a policy can depend on.
