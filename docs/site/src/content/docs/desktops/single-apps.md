---
title: Single apps
description: Run one app on another computer and use it in a window on your own computer.
---

Sometimes you need only one program from another computer, for example because it isn't available for your own, or because it needs a fast GPU or large files that are on the other one. Instead of a whole virtual desktop, you can open just that app. It gets a
window of its own, next to the programs of your own computer:

![Blender in a window with its own title and task bar button, in front of a local spreadsheet.](../../../assets/single-app.webp)

## Opening an app

Write the server's address after `ssh://`, and then the command that starts the app. This opens the file `Turbofan.blend` from your home folder on the server in Blender:

```sh
fae run ssh://zoe@server blender Turbofan.blend
```

You can leave out `zoe@` if your account has the same name on both computers. The app uses the files on the server, not those of your own computer.

When you close the window, the app ends. If you have unsaved changes, it can ask about them first, as usual. If only the connection breaks, the app keeps running on the server. It is still in the [list of your virtual
desktops](/fae/desktops/managing/#listing-virtual-desktops) on the server.

## Requirements

- Fae is installed on both computers, and the app on the server.
- You can sign in to the server with `ssh`.
- You use the Fae app, because this doesn't work in a browser.
