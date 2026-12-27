---
title: Policies
description: Decide who may connect, control, copy, record and more, and from where.
---

Decide what people may do in virtual desktops: that nobody copies files out, for example, that people outside the office can only watch, or that only one group may start virtual
desktops. You don't need policies to use Fae. For letting someone watch or use a virtual desktop, [sharing](/fae/collaboration/sharing/) is enough.

Policies are mostly for administrators of a shared server, because they count for everyone there, also for people in their own virtual desktops. Whatever someone allows with
`fae allow` or a link, a policy can still forbid.

You write policies in [Cedar](https://www.cedarpolicy.com), a small language that reads almost like a sentence:

```cedar
// Guests can't use the mouse and keyboard, whatever the owner says.
forbid (principal is Fae::Guest, action == Fae::Action::"control", resource);
```

[The policy reference](/fae/reference/policies/) lists every action and every condition.

## Policy files

Write your policies into one of these files:

| File | Who writes it | What it does |
| --- | --- | --- |
| `/etc/fae/policy.cedar` | An administrator | Replaces the default policies |
| `~/.config/fae/policy.cedar` | Anyone, for their own virtual desktops | Can only forbid more |

Changes apply within seconds, also to people who are connected.

Because the administrator's file replaces the default policies, begin with a copy of those. Otherwise nothing is allowed:

```sh
fae policy default | sudo tee /etc/fae/policy.cedar
```

With them, owners can do everything in their virtual desktops. Others can watch, listen, draw, chat, use the whiteboard and join calls. With control, they can
also use the mouse and keyboard, but not copy, transfer files or print.

## Examples

Nobody copies files or text out of a virtual desktop, not even its owner:

```cedar
forbid (
  principal,
  action in [Fae::Action::"clipboardCopyOut", Fae::Action::"fileDownload", Fae::Action::"print"],
  resource
);
```

People from outside the office network can only watch:

```cedar
forbid (principal, action == Fae::Action::"control", resource)
unless { context has address && context.address.isInRange(ip("10.0.0.0/8")) };
```

There are at most ten virtual desktops on a server. People read the message:

```cedar
@message("All desktops are taken. Try again later.")
forbid (principal, action == Fae::Action::"start", resource)
when { context.desktopsOnComputer >= 10 };
```

Large files and one folder stay on the server:

```cedar
forbid (principal, action == Fae::Action::"fileDownload", resource)
when {
  context.sizeBytes > 100000000 ||
  context has file && context.file.path like "/srv/secret/*"
};
```

Everyone with control can record the virtual desktop. By default, only its owner can:

```cedar
permit (principal, action == Fae::Action::"record", resource)
when { context.role == "control" };
```

AI agents can look, but not use the mouse and keyboard. For a single agent, write `principal == Fae::Agent::"Claude"`:

```cedar
forbid (principal is Fae::Agent, action == Fae::Action::"control", resource);
```

[One-time links](/fae/desktops/managing/#one-time-links) don't work:

```cedar
forbid (principal, action == Fae::Action::"join", resource)
when { context.oneTimeLink };
```

People can only connect from computers that your organization manages:

```cedar
@message("Use a computer that Example Corp manages.")
forbid (principal, action in [Fae::Action::"start", Fae::Action::"join"], resource)
unless { context.managedDevice };
```

For this last one, mark the computers that you manage. Either your device manager gives each of them a certificate, or your sign-in provider adds a claim. Set up either or both on the server:

```toml title="/etc/fae/devices.toml"
authorities = "/etc/fae/devices-ca.pem"     # issues certificates only to managed computers
revoked = ["/etc/fae/devices-revoked.pem"]  # optional

claim = "managed"                           # in the provider's ID token, or a SAML attribute
values = ["true"]                           # optional: any of these counts
```

The account `fae` has to be able to read the authorities. Restart the service after you change them. In a browser, people don't have to do anything else. In the app, they add `--device-certificate laptop.pem`, or `--managed-computer` on macOS and Windows. Links from `fae share` and connections over
SSH never count as managed.

## Testing

A mistake in a policy can lock everyone out. So check a file before you use it, and test what a person could do with it:

```sh
fae policy check my.cedar
fae policy test Zoe control --role control --address 10.1.2.3
fae policy test Zoe fileDownload --role owner --path /home/zoe/plan.pdf --bytes 5000
```

`fae policy test` says whether that is allowed, and which policy decided it.
