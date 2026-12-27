---
title: Policies
description: Decide what people can do in virtual desktops, and from where.
---

With policies, an administrator sets rules that everyone on a shared server has to follow. For example, you can stop people from downloading confidential files, let them connect only from the office, or limit how many virtual desktops there are.

If you only want to choose who can open your virtual desktop, you don't need a policy. [Sharing](/fae/collaboration/sharing/) is enough for that. Policies are stronger: if a policy forbids something, nobody can allow it by sharing, not even in their own virtual desktop.

## Writing a policy

Policies are written in [Cedar](https://www.cedarpolicy.com), a small language for such rules. Each policy permits or forbids something. This one stops guests from using the mouse and keyboard:

```cedar
forbid (principal is Fae::Guest, action == Fae::Action::"control", resource);
```

A policy has three parts: who (`principal`), what (`action`) and where (`resource`). A part without a value stands for everyone or everything. Conditions can follow, with `when` or `unless`. If one policy permits something and another one forbids it, it is forbidden.

You find all actions and conditions in the [policy reference](/fae/reference/policies/).

## Policy files

On a shared server, your policies are in `/etc/fae/policy.cedar`. This file replaces the default policies, and nothing is allowed without them. So start with a copy:

```sh
fae policy default | sudo tee /etc/fae/policy.cedar
```

New versions of Fae can add actions. They stay forbidden until this file permits them, so compare it with `fae policy default` after an update. The [clipboard history](/fae/desktops/files/#clipboard-history), for example, needs `keepClipboardHistory`.

The default policies allow this:

- **Owners** can do everything in their own virtual desktops.
- **People who watch** can see and hear the virtual desktop, draw, chat and join calls.
- **People with control** can also use the mouse and keyboard, but not copy text, transfer files or print.

Add your own policies at the end of the file. They apply within seconds, also to people who are connected.

Anyone can also forbid things in their own virtual desktops, with a file `~/.config/fae/policy.cedar`. It can't allow anything that the administrator forbids.

## Checking a policy

A mistake can lock everyone out, so check a file before you use it:

```sh
fae policy check my.cedar
```

You can also try out what someone could do. The answer contains the policy that decides it:

```sh
fae policy test Zoe control --role control --address 10.1.2.3
fae policy test Zoe fileDownload --role owner --path /home/zoe/plan.pdf --bytes 5000
```

## Examples

### Keeping data on the server

Nobody can copy text, download files or print, not even the owner of a virtual desktop:

```cedar
forbid (
  principal,
  action in [Fae::Action::"clipboardCopyOut", Fae::Action::"fileDownload", Fae::Action::"print"],
  resource
);
```

If this is too strict, forbid only large files and one folder:

```cedar
forbid (principal, action == Fae::Action::"fileDownload", resource)
when {
  context.sizeBytes > 100000000 ||
  context has file && context.file.path like "/srv/secret/*"
};
```

### Limiting the clipboard history

People can keep a [clipboard history](/fae/desktops/files/#clipboard-history), but on the server only if the server doesn't have the key:

```cedar
forbid (principal, action == Fae::Action::"keepClipboardHistory", resource)
when { context.storage == "server" && context.unlockedWith == "signIn" };
```

To forbid every clipboard history, remove `when` and the condition after it.

### Allowing control only from the office

People can use the mouse and keyboard only from your own network. From everywhere else, they can only watch:

```cedar
forbid (principal, action == Fae::Action::"control", resource)
unless { context has address && context.address.isInRange(ip("10.0.0.0/8")) };
```

### Limiting the number of virtual desktops

There can be at most ten on the server. Whoever tries to start another one sees the message:

```cedar
@message("All desktops are taken. Try again later.")
forbid (principal, action == Fae::Action::"start", resource)
when { context.desktopsOnComputer >= 10 };
```

### Letting others record

By default, only the owner of a virtual desktop can record it. With this policy, everyone with control can too:

```cedar
permit (principal, action == Fae::Action::"record", resource)
when { context.role == "control" };
```

### Limiting AI agents

Agents can see the screen, but not click or type. To limit only one agent, write `principal == Fae::Agent::"Claude"`:

```cedar
forbid (principal is Fae::Agent, action == Fae::Action::"control", resource);
```

### Turning off one-time links

Everyone has to sign in, because nobody can connect with a [one-time link](/fae/desktops/managing/#one-time-links):

```cedar
forbid (principal, action == Fae::Action::"join", resource)
when { context.oneTimeLink };
```

### Allowing only managed computers

People can connect only from computers that belong to your organization:

```cedar
@message("Use a computer that Example Corp manages.")
forbid (principal, action in [Fae::Action::"start", Fae::Action::"join"], resource)
unless { context.managedDevice };
```

For this, Fae needs a way to recognize these computers. Your device management can install a certificate on each of them, or your sign-in provider can send a claim. Write one or both into this file:

```toml title="/etc/fae/devices.toml"
# Issues certificates only to managed computers
authorities = "/etc/fae/devices-ca.pem"
# Optional
revoked = ["/etc/fae/devices-revoked.pem"]

# In the provider's ID token, or a SAML attribute
claim = "managed"
# Optional: any of these counts
values = ["true"]
```

The account `fae` needs permission to read the file with the authorities. Restart the service after you change it.

In a browser, the certificate is used by itself. In the app, people add `--device-certificate laptop.pem`, or `--managed-computer` on macOS and Windows. With a link from `fae share` or over SSH, a computer never counts as managed.
