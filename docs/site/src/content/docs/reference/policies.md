---
title: Policies
description: Every action that a policy can permit or forbid, and everything that it can ask about.
---

This page is for looking things up while you write a policy. [Policies](/fae/administration/security/policies/) under Security explains what they are for and where
they go, and has examples. `fae policy schema` prints the same as this page in Cedar's own form.

A policy has three parts: who does something, what they do, and in which virtual desktop or on which computer. Conditions can follow:

```cedar
forbid (
  principal in Fae::Group::"students",       // who
  action == Fae::Action::"fileDownload",     // what
  resource                                   // where, here everywhere
)
when { context.sizeBytes > 1000000 };        // only then
```

If no policy permits something, it isn't allowed. If one policy permits it and another forbids it, it isn't allowed either.

## Principals

| Written as | Who that is |
| --- | --- |
| `principal == Fae::Person::"zoe"` | Someone who has signed in, by the name that Fae knows them by: a username, an OAuth account, the name in a certificate, or an alias |
| `principal in Fae::Group::"engineers"` | Everyone in a [group](/fae/administration/users/groups/), of Fae itself or of the sign-in provider |
| `principal is Fae::Guest` | Everyone who came with a link from `fae share`, or without signing in |
| `principal == Fae::Guest::"Ana"` | A guest with this name. The virtual desktop's owner chose it, so it doesn't prove who they are |
| `principal is Fae::Agent` | Every [AI agent](/fae/desktops/agents/) |
| `principal == Fae::Agent::"Claude"` | The agent that the desktop's owner has given this name |

## Actions in a virtual desktop

"By default" is what Fae allows if an administrator hasn't written any policies.

| Action | What it allows | By default |
| --- | --- | --- |
| `join` | Connect and see the virtual desktop | Whoever the owner lets in |
| `control` | Use the mouse and keyboard | Everyone with control |
| `clipboardCopyOut` | Copy from the desktop | The owner |
| `clipboardPasteIn` | Paste into the desktop | The owner |
| `fileDownload` | Download files, and look into folders | The owner |
| `fileUpload` | Upload files | The owner |
| `print` | Print on their own printer | The owner |
| `listen` | Hear the desktop's sound | Everyone |
| `speak` | Let programs in the desktop use their microphone | The owner |
| `film` | Let programs in the desktop use their camera | The owner |
| `identify` | Use their smart cards and security keys in the desktop | The owner |
| `connectDevice` | Use devices such as serial ports in the desktop | The owner |
| `useChannel` | Connect programs in the desktop with programs on their own computer, with [`fae channel`](/fae/reference/commands/#fae-channel) | The owner |
| `draw` | Draw over the desktop | Everyone |
| `chat` | Read and write in the chat | Everyone |
| `whiteboard` | See and use the whiteboard | Everyone |
| `joinCall` | Join the call | Everyone |
| `showCamera` | Show their camera in the call | Everyone |
| `askAgent` | Ask AI agents, and answer their questions. They also need `control` and `chat` | Everyone with control |
| `record` | Record the desktop, and turn on time travel | The owner |
| `watchRecordings` | Watch and search recordings. To delete one, they also need `record` | The owner |
| `captureScreen` | Connect with an app that lets other programs capture its window. Only the app on Windows can prevent that, so without this action, nothing else can connect | Everyone |
| `skipWatermark` | See the picture without their name over it | Everyone |
| `skipHiddenWatermark` | See the picture without a hidden pattern | Everyone |

For AI agents, only `join` and `control` count: seeing the virtual desktop, and using its mouse and keyboard.

## Actions on a server

| Action | What it allows | By default |
| --- | --- | --- |
| `start` | Start a virtual desktop on a shared server | Everyone who can sign in |
| `observe` | See all servers and virtual desktops in the [admin console](/fae/administration/server/admin-console/) | Nobody |
| `manage` | End virtual desktops, send messages, sign people out and turn servers on and off | Nobody |
| `administer` | Change users, groups and the ways to sign in | Nobody |

## Conditions

What stands after `when` or `unless` can ask about these. Those marked as optional aren't always there, so ask first, such as
`context has address && …`.

For every action in a virtual desktop:

| Name | Type | What it is |
| --- | --- | --- |
| `context.role` | Text | `"owner"`, `"control"` or `"watching"`, as the virtual desktop's owner has decided. For AI agents, `"agent"` |
| `context.address` | IP address, optional | Where they connect from. It is missing for SSH and on the desktop's own computer. For IPv6, only the first half counts |
| `context.managedDevice` | Yes or no | Whether their computer is [managed by your organization](/fae/administration/security/policies/#examples) |
| `context.oneTimeLink` | Yes or no | Whether a one-time link has said who they are, instead of a way to sign in |

Also for `clipboardCopyOut` and `clipboardPasteIn`:

| Name | Type | What it is |
| --- | --- | --- |
| `context.contentType` | Text | `"text"`, `"richText"` or `"image"` |
| `context.sizeBytes` | Number | How much it is. Zero when someone has only said that they copied something |

Also for `fileUpload` and `fileDownload`:

| Name | Type | What it is |
| --- | --- | --- |
| `context.sizeBytes` | Number | How large the file is |
| `context.file` | Optional | The file. It is missing when Fae asks whether to offer transfers to someone at all |
| `context.file.path` | Text | Where it is on the virtual desktop's computer, such as `"/home/zoe/plan.pdf"`. A folder ends with a slash |
| `context.file.type` | Text | The end of its name in small letters, such as `"pdf"` |

For `start`:

| Name | Type | What it is |
| --- | --- | --- |
| `context.address` | IP address, optional | Where they connect from |
| `context.managedDevice` | Yes or no | Whether their computer is managed |
| `context.desktopsOnComputer` | Number | How many virtual desktops there are on the server already |
| `context.ownDesktops` | Number | How many of them are theirs. With a gateway, those on all servers count |
| `context.pool` | Text, optional | The [desktop type](/fae/administration/server/desktop-types/) that they want |

For `observe`, `manage` and `administer`, there are `context.address` and `context.managedDevice`.

## Resources

| Name | What it is |
| --- | --- |
| `resource.owner` | Whose virtual desktop it is, such as `resource.owner == Fae::Person::"zoe"` |
| `resource.display` | Its number |
| `resource.name` | Its name, if it has one. Ask with `resource has name` first |
| `resource == Fae::Computer::"render-1"` | The server, for the actions on a server |

## Annotations

Two notes can stand in front of a policy:

- `@message("…")` is what people read when the policy keeps them from something.
- `@id("…")` is the policy's name in the audit log and in `fae policy test`.
