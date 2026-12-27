---
title: AI agents
description: Ask an AI agent in the chat of a virtual desktop, and let it see the screen or use it for you.
---

An AI agent, such as Claude, can help you inside a virtual desktop. You ask your question in the chat, next to what you are working on. If you allow it, the agent can also look at the screen, or do
something for you with the mouse and keyboard while you watch.

![A question to an agent called Assistant in the chat, and its answer.](../../../assets/ask-agent.webp)

Fae doesn't come with an agent. You add one that you have already, with your own account or key for its AI model. Every agent that supports the [Agent Client Protocol](https://agentclientprotocol.com) works.

## Setup

Install [Node.js](https://nodejs.org) on the server and set up Claude's sign-in or key there. Then add Claude:

```sh
fae agent add Claude --mode default -- npx -y @agentclientprotocol/claude-agent-acp
```

`Claude` is the name in the chat, and you can choose another one. After `--` is the command that starts the agent. For other agents, it is in their documentation. With `--mode default`, Claude asks you before it changes a file or runs a command.

You need to do this only once. The agent is then in the chat of all your virtual desktops on this server.

## Questions

Move the pointer to the top edge of the window and choose **Chat** in the toolbar. Write `@Claude` and then your question. The agent also gets the messages that were in the chat before, and it can read your files on the server.

When the agent needs your permission for something, you see what it wants to do and can agree or refuse. **Stop** ends its work at any time.

## Seeing and using the screen

At first, an agent doesn't see your screen. Add it again with `--desktop` to change that:

- `--desktop see` lets it look at the screen, so that you can ask about an error message, a chart or a program that you don't know.
- `--desktop use` also lets it click and type, so that you can leave a task to it, such as filling in a long form.

```sh
fae agent add Claude --desktop use --mode default -- npx -y @agentclientprotocol/claude-agent-acp
```

An agent can do this only while it answers a question. You are asked before its first click in each answer, and you see its pointer with its name.

:::caution
While an agent can see the screen, pictures of it go to the company that runs the AI model. A website or an email on the screen can also contain text that is meant to mislead an agent, so watch what it does.
:::

## Shared virtual desktops

People in your virtual desktop can ask your agent too, but only while they have control. The agent works with your account and your files, no matter who asks.

An administrator can decide with [policies](/fae/administration/security/policies/) who can ask agents, and what agents can do.

## Removal

```sh
fae agent list
fae agent remove Claude
```
