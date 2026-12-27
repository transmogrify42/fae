---
title: AI agents
description: Ask an AI agent in the chat of a virtual desktop, and decide whether it can see the screen or use it.
---

Ask an AI agent, such as Claude, for help in the chat of a virtual desktop. If you allow it, it can also look at the screen to answer questions about it, or use the mouse
and keyboard to do something for you while you watch.

You bring your own agent. Any that supports the [Agent Client Protocol](https://agentclientprotocol.com) works.

## Setup

Add the agent once, on the computer that has the virtual desktop. After `--` comes the command that starts it:

```sh
fae agent add Claude --mode default -- npx -y @agentclientprotocol/claude-agent-acp
```

Then write `@Claude` and your question in the chat. It can also read what was written in the chat before.

![The chat of a virtual desktop with a spreadsheet. An agent answers a question about it.](../../../assets/agent.webp)

Set up the agent's own sign-in or key for its AI model first, as its documentation describes. An agent can reach the same files as you. With `--mode default`, you confirm each
change that Claude wants to make.

People whom you invite can ask it too, but only while they have control of the virtual desktop.

## Permissions

If you want help with what is on the screen, let the agent see the virtual desktop, or also use it. Without either, it can read only the chat:

```sh
# Only see it
fae agent add Claude --desktop see --mode default -- npx -y @agentclientprotocol/claude-agent-acp

# Also click and type
fae agent add Claude --desktop use --mode default -- npx -y @agentclientprotocol/claude-agent-acp
```

It can do this only while it answers someone, and you have to confirm its first click each time. Everyone sees its pointer, and **Stop** ends
its work at once.

:::caution
Think about this before you allow it:

- Pictures of the virtual desktop go to the company that runs the agent's AI model.
- A website or an email can contain text that misleads an agent. Watch what it does.
- An agent runs with your account. If its own settings let it run commands without asking, it can reach everything that you can.
:::

## Removal

List your agents, and remove one by its name:

```sh
fae agent list
fae agent remove Claude
```
