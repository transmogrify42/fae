---
title: AI agents
description: Ask an AI agent in the chat of a virtual desktop, and decide whether it can see the screen or use it.
---

You can add an AI agent, such as Claude, to a virtual desktop, and work with it there. You write to it in the desktop's chat. If you allow it, it can also look at the
screen to answer questions about it, or use the mouse and keyboard to do something for you while you watch. This page shows how to add an agent,
and how to decide what it may do.

Fae doesn't come with an agent. It works with any that supports the [Agent Client Protocol](https://agentclientprotocol.com).

## Setup

You do this once, on the computer that has the virtual desktop. After `--` comes the command that starts the agent:

```sh
fae agent add Claude --mode default -- npx -y @agentclientprotocol/claude-agent-acp
```

Then write `@Claude` and your question in the chat. The agent can read what was written there before.

It runs under your account, can reach your files, and uses its own sign-in or key for its AI model. With `--mode default`, this one asks
before it changes anything.

People whom you invite can ask it too, but only while they have control of the virtual desktop.

## Permissions

Without more, an agent knows only the chat. You choose whether it may see the virtual desktop, or also use it:

```sh
# Only see it
fae agent add Claude --desktop see --mode default -- npx -y @agentclientprotocol/claude-agent-acp

# Also click and type
fae agent add Claude --desktop use --mode default -- npx -y @agentclientprotocol/claude-agent-acp
```

It can do this only while it answers someone, and it asks you before its first click each time. Everyone sees its pointer, and **Stop** ends
its work at once.

:::caution
Think about this before you allow it:

- Pictures of the virtual desktop go to the company that runs the agent's AI model.
- A website or an email can contain text that misleads an agent. Watch what it does.
- An agent runs with your account. If its own settings let it run commands without asking, it can reach everything that you can.
:::

## Removal

```sh
fae agent list
fae agent remove Claude
```
