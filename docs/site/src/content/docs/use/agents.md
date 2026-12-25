---
title: AI agents
description: Add an AI agent to the chat of your desktops, and let it use the desktop.
sidebar:
  order: 10
---

Any program that speaks the [Agent Client Protocol](https://agentclientprotocol.com) can join the chat of your desktops. Add it
once:

```sh
fae agent add Claude --mode default -- npx -y @agentclientprotocol/claude-agent-acp
```

Write `@Claude` in the chat to ask a question. The agent gets what was written in the chat. It works with your account, your
files and its own sign-in or key. `--mode default` makes this agent ask before it changes something.

Guests can ask an agent only while they have control of the desktop.

## Let an agent see or use the desktop

```sh
fae agent add Claude --desktop see --mode default -- npx -y @agentclientprotocol/claude-agent-acp   # it can look
fae agent add Claude --desktop use --mode default -- npx -y @agentclientprotocol/claude-agent-acp   # it can click and type too
```

An agent can do this only while it answers someone. Each answer needs your permission before the first click. Everyone sees the
agent's pointer, and **Stop** ends its work at once.

:::caution
- Pictures of the desktop go to the company that runs the agent's model.
- A website or an email can contain text that misleads an agent. Watch what it does.
- An agent runs with your account. If its own settings let it run commands without asking, it can reach everything that you can.
:::

## See and remove agents

```sh
fae agent list
fae agent remove Claude
```
