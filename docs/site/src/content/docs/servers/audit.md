---
title: The audit log
description: See who connected, who had control and what was copied.
sidebar:
  order: 9
---

The log has one JSON object per line:

| Desktops | File |
| --- | --- |
| On a managed server | `/var/log/fae/audit.jsonl`, readable and writable only by root |
| Your own | `audit.jsonl` in a folder for each computer in `~/.local/state/fae` |

It has:

- who signed in and connected, and from where
- who had control
- who wrote in the chat, and what people allowed agents to do
- which files were copied, and how much text
- what a policy denied
- what administrators did in the console

It never has the content of files, text or messages.
