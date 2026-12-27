---
title: Single apps
description: Run one app on another computer and use it in a window of its own.
---

If you need only one program from another computer, you don't have to open a whole virtual desktop for it. Fae can show just that program, in a window among
your own. This is useful for something that you can't install on your own computer, or that needs the files or the power of the other one.

For example, this opens a picture on `server` with GIMP:

```sh
fae run ssh://server gimp picture.png
```

It behaves like any other window on your computer, but works with the files on the server. When you close it, the app ends.

Fae reaches the computer through SSH for this, so you need to be able to sign in there with `ssh`. Write the name as you would for `ssh`, such as
`ssh://zoe@server`. Fae and the app have to be installed there. This needs the Fae app, and doesn't work in a browser.
