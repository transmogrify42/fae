---
title: Audit log
description: Find out who connected to a virtual desktop, who controlled it, and what was copied.
---

The audit log is a file in which Fae writes down who did what. You need it when you have to find out afterwards who was in a virtual desktop, or whether someone
has copied a file. It is always on, and there is nothing to set up.

The log says:

- who signed in and connected, and from where
- who had control
- which files were copied, and how much text
- who wrote in the chat, and what people allowed agents to do
- what a policy denied
- what administrators did in the console

It never has the content of files, text or messages.

On a shared server, it is `/var/log/fae/audit.jsonl`, which only root can read and change. For your own virtual desktops, there is an `audit.jsonl` for each computer
in `~/.local/state/fae`.

Each line is one event, as JSON. This shows the latest ones as they happen:

```sh
sudo tail -f /var/log/fae/audit.jsonl
```
