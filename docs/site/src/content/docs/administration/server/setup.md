---
title: Shared server setup
description: Give everyone with an account on a Linux server their own virtual desktops.
---

With a shared server, a whole team can work on one powerful computer. You install Fae once, and everyone who has an account on the server can open virtual desktops in a browser or in the Fae app. Each person has their own virtual desktops, with their own files.

You need administrator rights on the server. If you are the only one who uses it, you don't need a shared server. Follow the [quick start](/fae/start/first-desktop/) instead.

## Setup

1. [Install Fae](/fae/start/install/) and a desktop environment on the server.

2. Start Fae for everyone. From then on, it also starts together with the server:

   ```sh
   sudo fae service setup
   ```

3. Allow port 443 in the firewall, for TCP and UDP.

To check that it works, open `https://server` in a browser, with the name of your server. Sign in with the username and password of your account on the server, and start a virtual desktop:

![The sign-in page, with fields for the username and the password, and the button Sign in.](../../../../assets/sign-in-form.webp)

## Connecting

Give everyone the address of the server. In a browser, it is `https://server`. In the Fae app, people enter `server`, or use a terminal:

```sh
# Opens your virtual desktop, or starts one
fae connect server

# Opens the one with the name work
fae connect server:work
```

If someone's username on the server is different from the one on their own computer, they write `zoe@server`. People who prefer a terminal on the server can also [use `fae start`](/fae/desktops/managing/).

## Sign-in methods

At first, people sign in with the password of their account on the server. If they already have another account in your organization, let them use that instead. You can also offer several methods at the same time:

| Method | When to use it |
| --- | --- |
| [OAuth](/fae/administration/users/authentication/oauth/) | People have accounts at a provider such as Keycloak, Okta, Entra ID or Google |
| [PKI](/fae/administration/users/authentication/pki/) | People have personal certificates or smart cards |
| [Username and password](/fae/administration/users/authentication/password/) | People have accounts on the server, or in a directory such as LDAP that the server uses |
| [SAML](/fae/administration/users/authentication/saml/) | Your provider doesn't support OpenID Connect |
| [Kerberos](/fae/administration/users/authentication/kerberos/) | You have Active Directory or FreeIPA, and people shouldn't have to type a password |

With each method, everyone also needs a Linux account on the server, because their programs and files belong to it. Fae can [create these accounts](/fae/administration/users/managing-users/#linux-accounts).

## Next steps

- [Give the server a certificate](/fae/administration/server/certificates/), so that browsers don't show a warning.
- [Make yourself an administrator](/fae/administration/server/admin-console/) in the admin console.
- [Write policies](/fae/administration/security/policies/), to decide what people can do, for example whether they can download files.

## Sign-in page

To show a text to everyone before they sign in, such as a legal notice, write it into the file `/etc/fae/banner.md`. You can use Markdown.

You can also change the picture on the page. Choose one of `coast` (the default), `foxglove`, `sunrise`, `mist`, `lake`, `sunset`, `shore` or
`mountain`:

```toml title="/etc/fae/page.toml"
theme = "lake"
```

## Unused virtual desktops

A virtual desktop keeps running after its owner disconnects, and its programs keep using the processor. To free the processor for others, Fae can suspend virtual desktops that nobody is connected to, and end them after a longer time. Both are off until an administrator sets the times:

```toml title="/etc/fae/idle.toml"
suspend-after-minutes = 60
end-after-hours = 72
```

Suspending pauses all programs, which then continue where they stopped as soon as someone connects. They stay in memory while they are paused, so suspending doesn't free any memory. It also pauses calculations and downloads that were meant to run overnight. A virtual desktop is neither suspended nor ended while an AI agent works in it or a recording is running.

Ending closes the programs and frees their memory. Unsaved work is lost, and nobody is warned beforehand, so this time should be long enough to cover a weekend.

Both times start when the last person disconnects, and changes to the file apply within seconds. Anyone can also set times for their own virtual desktops, in `~/.config/fae/idle.toml`. If both files set a time, the shorter one counts.

## Video bitrate

Everyone can [choose how much data video uses](/fae/desktops/display/#video-bitrate). To set a maximum for all virtual desktops on the server, write it into this file, in Mbit/s:

```toml title="/etc/fae/video.toml"
highest-bitrate = 12
```

It applies to virtual desktops that start after that. People can still choose a higher value in their settings, but don't get more. The maximum doesn't apply to still pictures, which Fae sharpens when nothing moves.

## Removal

To stop offering virtual desktops to everyone, for example before you uninstall Fae, run:

```sh
sudo fae service remove
```

Virtual desktops that are open keep running until people end them. Your settings in `/etc/fae` and the logs aren't deleted.
