---
title: Single apps
description: Run one app on another computer and use it in a window of its own.
---

Use a single program from another computer in a window among your own, without opening a whole virtual desktop. This is useful for something that you can't install on your
own computer, or that needs the files or the power of the other one.

For example, this opens a picture on `server` with GIMP:

```sh
fae run ssh://server gimp picture.png
```

It behaves like any other window on your computer, but works with the files on the server. When you close it, the app ends.

You need the Fae app on your own computer, because this doesn't work in a browser. On the other computer, Fae and the program have to be installed, and you have to be able to
sign in with `ssh`. Write its name as you would there, such as `ssh://zoe@server`.
