---
title: Audit log
description: Find out who connected to a virtual desktop, and what they did.
---

If a confidential file turns up somewhere, or you wonder who used a virtual desktop yesterday, look into the audit log. It is always on, and you don't have to set up anything.

The log contains:

- who signed in and connected, when, and from which address
- who had control
- which files were transferred, and how much text was copied
- who wrote in the chat, and what an AI agent was allowed to do
- what a policy denied
- which unused virtual desktops were suspended or ended
- what administrators changed in the console

It never contains what is in files, texts or messages.

## Reading the log

On a shared server, the log is the file `/var/log/fae/audit.jsonl`. Only administrators can read or change it. This shows new events as they happen:

```sh
sudo tail -f /var/log/fae/audit.jsonl
```

For your own virtual desktops, there is a file with the name `audit.jsonl` for each server in the folder `~/.local/state/fae`.

Each line is one event in JSON. This one shows that Ana left Zoe's virtual desktop 3, where Ana had control:

```json
{"time":"2026-12-27T06:15:54Z","desktop":3,"owner":"zoe","event":"left","person":"Ana","role":"control","address":"10.1.2.3"}
```

You can search the file with `grep` or `jq`, or send it to the program that collects the logs of your organization.
