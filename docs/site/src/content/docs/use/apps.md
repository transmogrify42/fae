---
title: Open a single app
description: Use one app from another computer in a window of its own.
sidebar:
  order: 6
---

```sh
fae run ssh://server gimp picture.png
```

The app opens in a window of its own, with no desktop around it. Closing the window closes the app.

This goes through SSH, so `server` is whatever you would give to `ssh`, such as `zoe@server`. Fae and the app have to be
installed there.
