# Fae

Fae is an open-source, GPU-accelerated virtual desktop system written in Rust.
It aims to be an alternative to Amazon DCV (formerly NICE DCV): full desktops
that run on a server, use its GPU, and are reached from a desktop client or a
browser.

**Fae is at an early stage.** It can run desktops on Linux and show them in a window,
on the same computer, over SSH or straight over the network. Everything under Goals is a goal,
not a working feature.

## Goals

- Easy to install and use: one package, one command, and good defaults.
- Real virtual desktops that need no monitor and keep running after you
  disconnect, not just screen streaming.
- Real GPU acceleration for the apps inside a session, including Chrome.
- NVIDIA GPUs first, then equal support for AMD and Intel, with one GPU shared between
  several sessions. It also has to work well with no GPU.
- Several people at once, on separate desktops or together on the same one.
- Full 4:4:4 color.
- Single sign-on.
- Hosts on Linux (Wayland and X11), Windows and macOS.
- A desktop client and a browser client.

See [docs/PLAN.md](docs/PLAN.md) for the full plan.

## Layout

| Crate | Purpose |
| --- | --- |
| `fae-server` | Server |
| `fae-client` | Desktop client |
| `fae-protocol` | Wire protocol shared by the server and clients |
| `fae-cli` | The `fae` command |

## Building

With a current stable [Rust toolchain](https://rustup.rs) and a C and C++ compiler. Linux
also needs `make`, `cmake`, `nasm`, `perl` and the development files for xkbcommon (`libxkbcommon-devel`
or `libxkbcommon-dev`). Red Hat, Rocky and Fedora also need `libstdc++-static`:

```sh
cargo build
cargo run -p fae-cli -- probe
```

On a Mac, `xcode-select --install` brings the compiler, and `cmake` comes from [Homebrew](https://brew.sh) or cmake.org.

On Windows, build with the `x86_64-pc-windows-gnu` toolchain in [MSYS2](https://www.msys2.org), which has
the C compiler, `make`, `cmake`, `nasm` and `perl`.

## Desktops

The browser client in `crates/fae-web/page` is TypeScript, and its result is in the repository, so building
Fae doesn't need it. After changing it, run `npm ci`, `npm test` and `npm run build` there.

`scripts/build-release.sh` builds `fae` as one file that runs on RHEL 8 and later, and on
other Linux systems from 2018 on. It needs no installation.

On Linux, with Xwayland and an X11 desktop such as Xfce installed:

```sh
fae start         # a desktop on the next free display number
fae start 32      # or on :32
fae start --name work
fae start :0      # share the desktop that is open on the computer's monitor
fae list
fae connect work  # shows it in a window; closing that leaves the desktop running
fae stop work     # or its number
```

`fae` alone opens a window where you can type an address or choose a desktop that you have opened
lately.

On a slow connection, `fae connect --less-data` leaves out some color detail and the original
pixels of still pictures. The window's title then says "reduced color".
`--limit 5` keeps the picture to 5 megabits per second. Others who watch the same desktop
aren't affected by either.

These choices and a list of resolutions are also in the settings. Rest the mouse at the top edge
of the desktop and choose **Settings**, or press Ctrl+Alt+Comma. On a Mac it is Ctrl+Cmd+Comma.
In the browser, while others are connected, the gear next to your name opens them.

Ctrl+Alt+Enter switches to full screen and back. On a Mac it is Ctrl+Cmd+F. In full screen on
Linux, shortcuts such as Alt+Tab go to the desktop instead of your own computer. If your computer
has several monitors, **Use all monitors** in the settings gives the desktop the same ones.

From another computer, put what you would give to `ssh` in front. `fae` must be installed
on both, and on the server be found by commands that run over SSH:

```sh
fae connect me@server:work
fae server:32     # the same, shorter
fae me@10.0.0.7   # your only desktop there
```

Fae signs in with SSH and shows the desktop over it. If the desktop's own port can be
reached, it then switches to that by itself, which copes better with bad networks and comes
back after an interruption. Otherwise it stays on SSH.

The desktop takes the size of the window.

To use a single app from another computer, without a desktop around it:

```sh
fae run server gimp picture.png
```

It gets a window of its own, like the apps on your computer. When you close it, the app closes too.

To go on with your phone or another computer, open the settings and choose **Show code** next to
**Another device**. Scan it, or copy the link. Everything stays open, and the desktop always takes the size
of the device that you are using.

To share a desktop, make a link for each person. They can watch, and with `--control` also use
the mouse and keyboard. That includes your files and everything you are signed in to:

```sh
fae share Zoë                       # add --control, or --browser for a link for browsers
fae people work                     # who is connected, and what they may do
fae people work --control Zoë       # or --watch, or --remove
```

Everyone sees where the others point. The faces at the top show who is there. Click them to
ask for control, to give it, to chat, or to draw over the desktop for the others.
Ctrl+Alt+Period opens the same list, or Ctrl+Cmd+Period on a Mac.
A spotlight shows everyone where to look. If the desktop is too large for someone's window, Fae
asks you whether to resize it to fit everyone.

The chat is only for the people who are connected, and is gone when the desktop ends. Whoever joins later
sees what was written before. Messages can have a little Markdown, and you can paste images.

The whiteboard is an empty page to draw and write on together. You can save it as a picture. It stays until
the desktop ends, and the apps in the desktop don't see it. If you are alone, rest the mouse at the top
edge to find it.

You can also talk to AI agents in the chat, such as Claude. Any program that speaks the
[Agent Client Protocol](https://agentclientprotocol.com) works. Set one up once, and it is in the chat of
all your desktops:

```sh
fae agent add Claude --mode default -- npx -y @agentclientprotocol/claude-agent-acp
```

Write `@Claude` to ask it something. It starts then, and gets what was written in the chat, but doesn't
see the desktop unless you let it. It works with your account and your files, and with its own sign-in or key. In this mode
it asks before it changes something, and whoever asked it answers, or you. Guests can only ask it if they
have control of the desktop.

Add `--desktop see` to let an agent look at the desktop, or `--desktop use` to let it click and type too:

```sh
fae agent add Claude --desktop use --mode default -- npx -y @agentclientprotocol/claude-agent-acp
```

It can only do that while it answers someone. The first time in each answer, Fae asks whether it may use the mouse
and keyboard. Everyone sees its pointer, **Stop** ends it at once, and the audit log has everything that it does.
Pictures of your desktop go to whoever runs the agent's model. A page or an email can contain text that tries
to give the agent a task, so watch what it does. All this is about the desktop's screen, mouse and keyboard. What an
agent does with your files and commands is up to its own settings. It runs with your account, so an agent that may
run commands without asking can reach all that you can. If you don't trust it with that, let its command start it
with another account.

Your picture there is the one from your sign-in provider, or else the one that your account has on
the login screen, such as `~/.face`. Guests have their initials.

Text and images that you copy in the desktop can be pasted on your own computer, and the other way
around. Text keeps its look, and can have up to 1 MiB. An image can have up to 32 MiB as PNG. What you
copy only goes to the desktop once something there pastes it. In a browser,
paste with Ctrl+V: a menu in the desktop doesn't know yet what you copied elsewhere. Guests
can't use the clipboard in either direction, also with control.

You hear what the desktop plays, and so does everyone who watches. **Sound** in the settings turns
that off for you. In a browser, sound starts after your first click or key. Nothing has to be
installed on the server: Fae is the sound server for its own desktops, and speaks PulseAudio's
language, which nearly all programs know. Programs that only know PipeWire stay silent, and so do
those that only know ALSA, unless ALSA's PulseAudio plugin is installed. Sound is always stereo.

When a program in the desktop starts to record, Fae asks whether it may use your microphone. While it
records, a button at the top shows whether it hears you, and turns the microphone off and on. Fae
forgets your answers when you close the window. By default only the desktop's owner can speak. In
browsers, this needs HTTPS and a recent version. Echoes of your speakers and noise are removed.
Programs can also record what the desktop plays.

The people in a desktop can also call each other, without another app. Open the panel and choose **Call**.
Everyone else in the desktop is asked whether they want to join, with their microphone or just to listen. Nobody's
microphone or camera is on before they turn it on. The panel shows who is in the call and who talks, and the
buttons next to it mute you, show your camera and leave. Nobody outside the desktop can join or be called.
If the desktop is being recorded, everyone is told so before they join. The recording then has the voices of the call,
but not the cameras.

Your camera works the same way: Fae asks when a program in the desktop starts to film, and a button
at the top shows whether it sees you. Nothing has to be installed on the server for this. Programs
load a small library of Fae's, which gives them **Your camera**. It doesn't work for programs that
use PipeWire's cameras, for 32-bit programs, and in Flatpak. By default only the desktop's owner can film.

Gamepads work in games that use SDL, which most do, in Wine through it, and in browsers, with vibration. Plug one
in, press a button, and it is there, also in the middle of a game. Everyone who may control the desktop
can bring one, up to 16 in all. Nothing has to be installed on the server for this either.

Smart cards work with Fae's own client: programs in the desktop use the reader on your computer, for
signing in to websites, signing documents or SSH. Fae asks when a program wants to use your card, and
a button at the top turns that off and on. The server needs the software for your card, such as
OpenSC, but no reader and no `pcscd`. On Linux, your computer needs `pcscd`. Readers on the server
itself don't show up in the desktop. Browsers can't use smart cards for this. By default only the
desktop's owner can.

Security keys work with Fae's own client too, for websites that ask for a passkey or a second factor,
and for SSH. Plug the key into your computer, answer Fae's question, and touch it. The server needs
nothing for this. On Windows, only administrators can use it, because Windows keeps
security keys to itself. Browsers don't let pages do this. By default only the desktop's owner can.

Serial devices, such as an Arduino, a network switch's console port or a 3D printer, work with Fae's own
client. Plug the device into your computer, open the settings, and turn it on under **Devices**. In the
desktop it is `/dev/ttyUSB500`, or the next free number. Other programs on your computer can't use it
at the same time. On Linux, your account needs to be in the group that may use serial ports, often
`dialout`. A few programs don't see it: 32-bit ones, those in Flatpak or Snap, and those that don't
use the system's C library, such as `arduino-cli`. By default only the desktop's owner can connect
devices.

USB devices that need their own program work the same way, such as an Android phone with `adb`,
a programmer or debugger for microcontrollers, a logic analyzer, or a device that takes updates with
`dfu-util`. On Linux, your account needs permission for the device. The program for it often brings a
udev rule that gives it, and your computer needs that rule, not the server. On Windows, the device
needs the WinUSB driver. When a device restarts as a different one, as phones do for updates, turn it
on again. Webcams, sound cards, disks and keyboards don't work this way.

3D mice, such as a SpaceMouse, work with Fae's own client while its window has the focus. In the
desktop they work in programs that support `spacenavd`, such as Blender, FreeCAD and OpenSCAD. The
server needs nothing for this. If your computer runs Linux, it needs `spacenavd`.

Your own programs and scripts in the desktop can work together with a program on your computer. You name a
channel when you connect, and choose the command for it. This one shows notifications on your own computer:

```sh
fae connect work --channel notify='notify-send -- "$(cat)"'
```

Then, in the desktop:

```sh
cargo build; echo "The build is done" | fae channel notify
```

What goes into `fae channel` is the input of your command, and what the command prints comes back. That works in every
language, and also for longer conversations, because both directions stay open. The desktop can't choose what runs on
your computer, but it does choose what your command reads, so don't pass that to a shell. The command
ends when the program in the desktop does, or when the connection is lost. Channels need Fae's own client, and by
default only the desktop's owner can have them.

Touch screens and pens work as what they are, with several fingers and with a pen's pressure and
tilt. In the native client, a pen is only a mouse so far. Pull down from the middle of the top edge to
get Fae's panel with a finger.

On a phone or a tablet, open the desktop's link in the browser. The button at the top opens the
keyboard. If the desktop is too large for the screen, zoom and move it with two fingers.

Programs in the desktop can print on your own computer. Choose **Your-printer** when you print. A
browser then shows its own dialog for printing, and the native client opens the document as a PDF, to print from
there. Nothing has to be installed on the server, and its own printers are still in the list. By
default only the desktop's owner can print, because printing takes the document out of the desktop.

To copy files, drop them on the desktop's window, which puts them in its Downloads folder, or open
**Files** next to the whiteboard. It shows the desktop's folders, and can upload and download. Files
never go ahead of what you type and see, so the desktop stays quick. If the connection drops, Fae
starts the file over by itself. A file that hasn't arrived whole never shows up, and nothing that is
there already is replaced unless you say so. Fae's own window asks where to save a file. Whole folders have to be compressed first. On Wayland, dropping files on
Fae's own window doesn't work yet. Guests can't copy files.

To record a desktop, open the settings and choose **Recording**. A red mark tells everyone in the desktop
that it is on. A recording has the picture, the sound, the pointers and drawings, and what people say
into the microphone while an app in the desktop uses it. It doesn't have the chat, the whiteboard or
what someone types, except where that shows on the screen. A password that an app shows is in the recording like
everything else. You can play a recording in Fae, but not in other programs.
Fae reads the text on the screen while it records, on the desktop's own computer. So you can search a
recording, or all of them, for something you saw, an app or a window, and the timeline shows which app was in front. The
magnifying glass at the top, or Ctrl+F while you watch, opens the search. An
administrator can turn reading off with `read-text = false`.

If the desktop has an AI agent, drag over a part of the timeline and choose **Ask an agent** to ask what
happened in it. The agent gets the names of the apps and windows and the text of that part, but no pictures. Only
you see the answer, and the agents in the chat don't know about it. Text from your screen goes to whoever
runs the agent's model, so choose one that you trust with it.
**Time travel** keeps only the last minutes or hours, so that you can go back and look at something again. It is
gone when the desktop ends.

Recordings are encrypted files in `~/.local/state/fae/recordings` on the desktop's computer. The keys
are next to that folder, in `recording-keys`. By default only the desktop's owner can record, watch and delete.
With this policy, everyone who has control can record too:

```
@id("participants-record")
permit (principal, action == Fae::Action::"record", resource)
when { context.role == "control" };
```

`watchRecordings` works the same way. Guests who may watch see the recordings of the desktop as
it runs now, and not older ones. Deleting takes both.

Policies can change who may connect, have control, hear the desktop, speak, film, join calls, show their camera there, use their smart cards and security keys, connect devices, use channels, draw, use the whiteboard, chat, ask agents, copy out,
paste in, upload and download files, print, capture the screen, record, watch recordings, and see the desktop without a watermark or a hidden one. They are written in [Cedar](https://www.cedarpolicy.com). An administrator's are in `/etc/fae/policy.cedar`. In
`~/.config/fae/policy.cedar` you can forbid more for your own desktops. Changes apply within
seconds, also to those who are connected:

```sh
fae policy default                  # what Fae allows without a file, to start from
fae policy schema                   # everything that policies can be about
fae policy check my.cedar
fae policy test Zoë control --role control --address 10.1.2.3
fae policy test Zoë fileDownload --role owner --path /home/zoe/plan.pdf --bytes 5000
```

People can have a watermark over the desktop, with their name, the computer and the date. A photo of the
screen then shows whose it was. This policy puts it over the picture of everyone but the owner:

```cedar
forbid (principal, action == Fae::Action::"skipWatermark", resource)
when { context.role != "owner" };
```

It is part of the video, so it can't be turned off in a client. People who have one can't watch recordings, because
recordings have none. Each of them needs a video of their own, which takes about one CPU core while much moves.

There is also a watermark that people don't see. It makes half of the picture's pixels darker by one step of 255, in a
pattern that is different for each connection. It is off unless a policy like this turns it on:

```cedar
forbid (principal, action == Fae::Action::"skipHiddenWatermark", resource)
when { context.role != "owner" };
```

If a screenshot or a photo of the desktop turns up somewhere, `fae watermark` says whose picture it was:

```sh
fae watermark screenshot.png
fae watermark photo.jpg --screen 1920x1080 --corners 81,34 1667,2 1633,1044 32,1008
```

A photo needs the size of the desktop, and the places of its four corners in the photo. The
answer comes from the audit log. On a managed server that is `--log /var/log/fae/audit.jsonl`, which only
administrators can read. People on their own desktops can change their own log, so there it only traces guests without control.
Someone who knows about the pattern can destroy it, for example with strong compression, and a picture without one proves nothing.
In many places you have to tell people that you do this.

AI agents have a role of their own. They join to see the desktop, and need control to use it. This policy
keeps all agents away from the mouse and keyboard, and `principal == Fae::Agent::"Claude"` would be about one:

```cedar
forbid (principal is Fae::Agent, action == Fae::Action::"control", resource);
```

Policies for files can depend on the path, the type and the size. This one keeps large files and
everything in one folder where they are:

```cedar
forbid (principal, action == Fae::Action::"fileDownload", resource)
when {
  context.sizeBytes > 100000000 ||
  context has file && context.file.path like "/srv/secret/*"
};
```

Fae notes who connected, who had control, who wrote in the chat, what people allowed agents to do, what was denied and how much text
and which files were copied, but never what is in them, in `audit.jsonl` in a folder for each computer in `~/.local/state/fae`.

Without SSH, use the link that `fae start` prints, or make another with `fae url work`.
A link lets one person in, once, within a day. If the connection drops, the window comes
back by itself. If you close the window, the same link brings you back for another day, as
long as your computer has a keychain. It works nowhere else after that.

`fae start :0` shares the desktop that is open on the computer's own monitor. With X11, the
monitor is dark while you use it from another computer, and its keyboard and mouse do nothing.
When you leave, the screen is locked. `--keep-monitor` leaves the monitor on.

With Wayland, the monitor stays on, and you can't see or unlock a locked screen. GNOME shares its
desktop without a question. Other desktops ask at the monitor the first time, and remember the
answer. They need PipeWire and a portal with remote control, which KDE has.

On Windows and macOS, `fae start` always shares the open desktop. Run it at the computer, not over SSH.
The monitor stays on there. macOS asks once whether your terminal may record the screen and control the
computer. Allow both in System Settings under Privacy & Security, and open the terminal again.

If a computer sleeps, Fae's window wakes it once you have connected to it before. Wake-on-LAN has
to be on there, and both computers have to be in the same network.

To use a browser instead, where nothing has to be installed, open the link that
`fae url --browser` prints. The browser warns about the certificate, because the desktop made
it itself. Only Chrome has been tried so far.

There is no warning if you give Fae a certificate that your browsers trust, for example from
your organization, or for this computer's own name from Let's Encrypt or `tailscale cert`:

```sh
export FAE_CERTIFICATE=~/server.crt FAE_KEY=~/server.key     # for example in your ~/.profile
fae start 32
```

Links then have the name from the certificate in them. Fae reads the files again every hour, so
a renewed certificate works without a restart. An administrator can set both for everyone. Then
everyone who starts desktops has to be able to read the key.

With `fae` and SSH on your computer, there is no warning, and the desktop needs no open port:

```sh
fae tunnel server:32      # shows a link for your browser, and works until you end it
```

Or give the desktop a password, and connect with that as often as you like:

```sh
fae password work --control # on the server. Without --control, the password only allows watching
fae connect fae://server:8032
```

Or open `https://server:8032` in a browser.

A link works in place of the password there too. That way, other people on your computer
can't see it in the list of running programs.

Both use port 8000 plus the display number, such as 8032 for `:32`. Allow it for UDP in the
server's firewall, and for TCP too: where a network blocks UDP, Fae uses HTTPS on the same
port, which is slower when data gets lost, above all if the server
doesn't let everyone use BBR (`sysctl net.ipv4.tcp_allowed_congestion_control`). `fae start --port` picks another one, and
`--local` opens none. Without a certificate of yours, links have the server's own name for itself in them. If your computer
doesn't know that name, replace it with the server's address.

A desktop runs as you, needs no root, and keeps running after you close the terminal.
Your own terminals can open apps in it with `DISPLAY=:32` if `xauth` is installed.
Other users can't open the display. `fae start --help` lists the options.

Without a usable GPU it draws on the CPU, and says so. On NVIDIA, the driver's
`nvidia-drm` module must be loaded with `modeset=1`. GNOME needs you to be logged in
properly, for example over SSH, and not through `sudo` or `su`.

`scripts/benchmark.sh` measures frame rate, delay and CPU use on your computer
([results without a GPU](docs/results/streaming-cpu.md)).

## For many people

An administrator can let everyone with an account on a computer sign in over the network, with
Fae's client or a browser. They sign in as the computer already checks them, through PAM.

```sh
sudo install target/release/fae /usr/local/bin/fae
sudo fae service setup              # again after an update; `fae service remove` undoes it
```

People then open `https://server`, or use the client:

```sh
fae connect fae://zoe@server        # opens Zoë's desktop, or starts one
fae connect fae://zoe@server/work   # opens one of several
```

| File | What it is for |
| --- | --- |
| `/etc/fae/service.env` | `FAE_CERTIFICATE` and `FAE_KEY`: files with a certificate that browsers trust. The account `fae` has to be able to read them |
| `/etc/fae/banner.md` | What people read before they sign in, such as a legal notice, in Markdown |
| `/etc/fae/page.toml` | What the sign-in page looks like: `theme = "foxglove"`, `"sunrise"`, `"coast"`, `"mist"`, `"lake"`, `"sunset"`, `"shore"` or `"mountain"`. People can pick another in their browser |
| `/etc/fae/policy.cedar` | Who may do what, and how many desktops can run |
| `/etc/fae/openid.toml` | Signing in with your organization's provider. See below |
| `/etc/fae/saml.toml` | The same with a SAML provider. See below |
| `/etc/fae/certificates.toml` | Signing in with a certificate or a smart card. See below |
| `/etc/fae/kerberos.toml` | Signing in with a Kerberos ticket. See below |
| `/etc/fae/servers.toml` | The servers behind a gateway. See below |
| `/etc/fae/pools.toml` | The kinds of desktops that people can start. See below |
| `/etc/fae/gateways.toml` | The gateways that this server trusts. See below |
| `/etc/fae/recordings.toml` | Where recordings go, for how long, and how far back time travel can go: `folder = "/recordings"`, `days = 30`, `remember-hours = 24`, and whether to read the text on the screen for searching: `read-text = false`. All are optional. Old recordings are deleted when their owner starts a desktop or opens the list |
| `/etc/fae/history.toml` | How long to keep the history: `days = 90`. See below |
| `/etc/fae/devices.toml` | How Fae knows which computers your organization manages. See below |
| `/etc/pam.d/fae` | How people sign in with their password, and who may at all |
| `/etc/fae/tokens/` | The hashes of tokens for programs. See below |
| `/var/lib/fae/history/` | How desktops were used and how busy servers were, for the console |
| `/var/log/fae/audit.jsonl` | The audit log, which only root can read and change |

This policy allows ten desktops on the computer. People read the message:

```
@message("All desktops are taken. Try again later")
forbid (principal, action == Fae::Action::"start", resource)
when { context.desktopsOnComputer >= 10 };
```

### Several servers

People can have one address for the desktops on all your servers. The computer behind that address is the
gateway. Every computer runs the same service.

On the gateway:

```sh
sudo fae service setup
sudo fae service key                # prints a command for the servers
```

On each server, run `sudo fae service setup` and then that command. It prints what the gateway needs in
`/etc/fae/servers.toml`:

```toml
[[servers]]
name = "render-1"                   # what people see
address = "fae://render-1:443"
fingerprint = "78a387cf115fdae40e72de06e75b97fa31574529d052d53a9be9ea41fdab275f"
```

People sign in at the gateway, see their desktops on all servers, and start new ones where there is most
room: Fae compares processors, memory, NVIDIA GPUs and how many desktops there are. Their connection goes
through the gateway, so only the gateway has to be open to them. Servers need port 443 open to the gateway,
over UDP or TCP.

- Set up single sign-on, the banner, the page and the kinds of desktops on the gateway only. The policies
  about what people do in a desktop are on the servers, which also need the accounts. `context.ownDesktops` counts someone's desktops on all servers that answer.
- A server trusts its gateway to say who people are, except root. Only root can read the gateway's key,
  `/etc/fae/gateway.key`. To stop trusting it, remove its key from `/etc/fae/gateways.toml` on the server.
- Desktops keep running when the gateway or the service on a server restarts, and clients come back by
  themselves. If a server is away, people read which one, and can use the others.
- The clocks of the computers can't differ by more than a minute.
- A gateway can have desktops itself. Add it to its own list like any other server.
- `sudo fae service sign-out` belongs on the gateway.

### Kinds of desktops

By default, people get the desktop that is installed. To give them a choice, list what they can start in
`/etc/fae/pools.toml`, on the gateway if there is one:

```toml
[[pools]]
name = "Office"                     # what people choose

[[pools]]
name = "CAD"
servers = ["render-1", "render-2"]  # only there. Without this, on all servers
command = ["startxfce4"]            # what runs in it. Without this, what is installed
```

Policies decide who can start which. People only see those that they can start, and nobody is asked if there is
only one. This keeps CAD desktops for one group, and lets everyone have two desktops:

```cedar
forbid (principal, action == Fae::Action::"start", resource)
when { context has pool && context.pool == "CAD" }
unless { principal in Fae::Group::"engineers" };

forbid (principal, action == Fae::Action::"start", resource)
when { context.ownDesktops >= 2 };
```

The first belongs on the gateway, and the second on the servers. To limit the processors and memory that each
person's programs can use, set `CPUQuota=` and `MemoryMax=` for `user-.slice` in systemd.

### Containers as templates

A kind of desktop can run in a container. Then it is the same on every server, whatever is installed there:

```toml
[[pools]]
name = "CAD"
image = "registry.example.com/cad:2026.1"
options = ["--volume=/projects:/projects"]  # more for Podman, if you need it
```

```dockerfile
FROM rockylinux/rockylinux:10
RUN dnf install -y dbus-daemon epel-release && dnf install -y xfce4-session xfdesktop xfwm4 xfce4-panel
CMD ["dbus-run-session", "startxfce4"]
```

- Each desktop starts fresh from the image. People's own files are there, and stay when the desktop ends.
  Everything else that a desktop has written is gone.
- To change the desktops, build an image with a new tag and write that in `pools.toml`. To go back, write the old
  tag. Desktops that are open keep theirs.
- Podman runs the container as the person, without root and without `--privileged`. Accounts need a range of
  other user IDs in `/etc/subuid` and `/etc/subgid`, which `useradd` gives them.
- For NVIDIA GPUs, install the NVIDIA Container Toolkit and run
  `sudo nvidia-ctk cdi generate --output=/etc/cdi/nvidia.yaml` on each server.
- The image needs a glibc that is at least as new as on the computer that built Fae.
- Podman gets the image when someone first needs it on a server, and keeps it for them. People read that it takes a
  while. It can't keep images on network storage. If homes are there, write
  `rootless_storage_path = "/var/tmp/containers-$UID"` below `[storage]` in `/etc/containers/storage.conf`.

`fae start --image IMAGE` does the same without the service.

### Files that follow people

If homes are on shared storage, people have their files on every server already. Otherwise Fae can copy them. Write
`/etc/fae/profiles.toml` on each server:

```toml
folder = "/srv/profiles"  # shared storage that all servers mount, such as NFS
# leave-out = [".cache", ".local/share/Trash", ".local/share/containers", ".Xauthority"]
# versions = 30
```

- Before someone's first desktop on a server, their home gets what is new. After their last one ends, the shared
  folder gets what they have changed. In between, nothing goes over the network.
- `leave-out` has the paths in the home that stay on their server. Your list replaces the usual one above.
- If someone has changed the same file on two servers, the newer one stays, and the older one is next to it, such as
  `plan (from server-1).odt`. In folders that start with a dot, where programs keep their settings, only the newer
  folder stays.
- `fae profile versions` lists how someone's files were before, and `fae profile back 12` brings version 12 back.
- If the shared folder can't be reached, people work with the files that their server has, and read that the others
  aren't there.
- People need the same user ID on all servers. Root makes a folder for each person in the shared one. If your NFS server
  doesn't let root do that, make them yourself. Each belongs to its person, with mode 700.

### Turning servers on and off

A gateway can turn servers off while nobody needs them, and on again. It runs your own command for that, so it
works with every cloud, hypervisor and machine. Write this at the top of `/etc/fae/servers.toml`:

```toml
[power]
command = ["/usr/local/sbin/power"] # gets "on" or "off", and the server's name
ready = 1                           # how many servers of each kind stay on with room for a desktop
idle-minutes = 30                   # how long a server has no desktops before it goes off
desktops = 20                       # how many a server takes. Without this, there is no limit
```

For Amazon EC2, the command could be this script:

```sh
#!/bin/sh
case "$2" in
    render-1) id=i-0123456789abcdef0 ;;
    render-2) id=i-0fedcba9876543210 ;;
esac
case "$1" in
    on) aws ec2 start-instances --instance-ids "$id" ;;
    off) aws ec2 stop-instances --instance-ids "$id" ;;
esac
```

The command runs as root. It only has to begin the change, and should fail if it can't. A server that uses more
than 80% of its processors, memory or GPU counts as full. If no server has room for someone, Fae turns one on
and tells them that it takes a few minutes. Administrators can also turn servers on and off in the console.

A server that has never answered, or not for ten minutes, counts as off too. So the list can have machines that your
command makes when they are needed.

### Chat rooms for teams

People in a desktop can always chat with each other, and that chat ends with the desktop. A room for a team stays. Write
`/etc/fae/rooms.toml` where people sign in, which is the gateway if you have one:

```toml
[[rooms]]
name = "Everyone"

[[rooms]]
name = "Animation"
groups = ["animators"]
people = ["ana"]
```

- A room without `groups` and `people` is for everyone who can sign in. Groups come from the system and from your
  sign-in provider.
- Everyone finds their rooms in the chat of any desktop, also when they are alone there.
- A room keeps its last 500 messages in `/var/lib/fae/rooms`. The desktops and the servers behind a gateway never see
  them. They aren't encrypted there, so an administrator can read them.
- A change to this file counts within five minutes, or when someone opens a desktop.

### Accounts that Fae makes

With single sign-on, servers don't need accounts in advance. Write `/etc/fae/accounts.toml` on them:

```toml
create = true
```

Then people get an account when they first come from your provider or your gateway. It has no password. Its user ID
comes from the person's name, so it is the same on all servers and fits
[files that follow people](#files-that-follow-people). Names that Linux doesn't take, such as addresses, need a
`domain` or `accounts` in the provider's settings.

### In Kubernetes

[`deploy/kubernetes`](deploy/kubernetes) has a gateway that makes a pod for each desktop and removes it when nobody
uses it. The pods aren't privileged.

1. Copy `fae` into that folder. Put the programs that people need into `Containerfile`, build both images and push them.
   Write their names in `gateway.yaml` and `pod.yaml`.

2. Make keys and certificates. This prints the key first, and then the fingerprint of your pods:

   ```sh
   mkdir -p gateway gateway-certificate servers certificate
   fae() { settings=$1 state=$2; shift 2; podman run --rm --volume "$PWD/$settings:/etc/fae:Z" \
       --volume "$PWD/$state:/var/lib/fae:Z" registry.example.com/fae-gateway:1 fae service "$@"; }
   fae gateway gateway-certificate key
   fae gateway gateway-certificate trust KEY
   fae servers certificate trust KEY
   ```

3. Write `gateway/servers.toml`, with as many pods as there can be. They all have the same fingerprint:

   ```toml
   [power]
   command = ["sh", "/etc/fae/power.sh"]
   desktops = 1
   ready = 2

   [[servers]]
   name = "desktop-1"
   address = "fae://desktop-1.desktops:443"
   fingerprint = "78a387cf115fdae40e72de06e75b97fa31574529d052d53a9be9ea41fdab275f"
   ```

   The folder `gateway` also needs `pod.yaml`, `power.sh` and the settings of your provider, such as `openid.toml`. The
   folder `servers` needs `accounts.toml` as above, and `profiles.toml` with `folder = "/srv/profiles"`.

4. Make a volume claim named `fae-profiles` for people's files. Many pods write there, so it needs `ReadWriteMany`.
   Then start the gateway:

   ```sh
   kubectl create secret generic fae-gateway --from-file=gateway
   kubectl create secret generic fae-gateway-certificate --from-file=gateway-certificate
   kubectl create secret generic fae-certificate --from-file=certificate
   kubectl create configmap fae-settings --from-file=servers
   kubectl apply --filename=gateway.yaml
   ```

When a pod is deleted, its desktops end, and people's files go to the volume first. For NVIDIA GPUs, add
`nvidia.com/gpu: 1` to the limits in `pod.yaml`.

### The console

Administrators see all servers and desktops at `https://server/console`, or at the gateway's address if there
is one. They can end desktops, show people a message, sign them out, and keep new desktops away from a server,
for example before an update. The console also shows how much desktops were used, how well connections worked
and how busy the servers were. It never shows what is on a desktop.

Nobody is an administrator until `/etc/fae/policy.cedar` says so. The file takes the place of the policies
that Fae comes with, so start with `fae policy default` if you don't have it yet, and add for example:

```cedar
// Members of this group can do everything in the console.
permit (
  principal in Fae::Group::"fae-admins",
  action in [Fae::Action::"observe", Fae::Action::"manage"],
  resource
);

// Others can only look.
permit (principal in Fae::Group::"support", action == Fae::Action::"observe", resource);
```

Behind a gateway, only the gateway's policies decide this. What administrators do is in the audit log of the
computer that did it, as `managed`.

Fae keeps the history for 90 days in `/var/lib/fae/history`. To change that, write `days = 30` to
`/etc/fae/history.toml`, or `days = 0` for no history. Everything stays on your own computers. You can delete
the files at any time.

### The management API

Programs can do what the console does. Make a token, and permit in the policies what it may do, by its name:

```sh
sudo fae service token monitoring
```

```sh
curl -H "Authorization: Bearer $TOKEN" https://server/api/status
curl -H "Authorization: Bearer $TOKEN" "https://server/api/history?days=30"
curl -H "Authorization: Bearer $TOKEN" https://server/api/orders \
  -d '{"does": "announce", "text": "The servers restart at 18:00."}'
```

| Order | What it does |
| --- | --- |
| `{"does": "end", "server": "render-1", "display": 3}` | Ends a desktop and its apps |
| `{"does": "announce", "text": "…"}` | Shows a message on all desktops. With `server`, only there, and with `display`, only on that desktop |
| `{"does": "rest", "server": "render-1", "rests": true}` | Keeps new desktops away from a server, until `false` |
| `{"does": "turn", "server": "render-1", "on": false}` | Turns a server off or on, with the command in `servers.toml` |
| `{"does": "sign-out", "person": "zoe"}` | Makes someone sign in again everywhere |

`server` is only needed behind a gateway. If something fails, the answer isn't 200 and has the reason in
`problem`. `sudo fae service token monitoring --remove` makes the token worthless.

### Single sign-on

People can sign in on the page of an OpenID Connect provider, such as Keycloak, Okta, Entra ID or
Google. Register Fae there as a client with the redirect address `https://server/`. It has to be the
address that people use, also with Fae's own client.

Then write `/etc/fae/openid.toml`. Changes count right away:

```toml
name = "Example Corp"                       # on the button: "Sign in with Example Corp"
issuer = "https://id.example.com/realms/example"
client = "fae"
secret-file = "/etc/fae/openid.secret"      # only root should be able to read it

# The rest is optional.
passwords = false                           # people can't use their account's password
scopes = ["profile", "email"]               # what Fae asks for
person-claim = "preferred_username"         # what says who someone is
groups-claim = "groups"                     # what says which groups they are in
domain = "example.com"                      # zoe@example.com is zoe here
```

People need an account on the computer, and get the one with their name. Choose a claim that
people can't change themselves at the provider. Accounts of programs, with a number below 1000, are
never used this way.

Fae's own client opens the browser, which asks whether both show the same number. If you haven't
just started the client yourself, don't continue.

Without accounts for everyone, these rules say who uses which. The first one that fits counts,
and nobody else gets in:

```toml
[[accounts]]
person = "zoe"
account = "admin"

[[accounts]]
group = "engineers"
account = "ec2-user"
```

People who share an account have their own desktops, and the audit log has their own names. They
still share the account's files and can reach each other's programs.

### SAML

If your provider only speaks SAML, use this instead of OpenID Connect. Register Fae there with
`https://server.example.com/saml` as both its entity ID and the address for answers, which some
call the ACS URL. Sign with SHA-256 or better, and turn encryption off, because HTTPS already
protects the answers. Save the provider's metadata as a file and write `/etc/fae/saml.toml`:

```toml
name = "Example Corp"                       # on the button: "Sign in with Example Corp"
address = "https://server.example.com"      # what people open in their browser
metadata = "/etc/fae/saml-metadata.xml"     # from the provider

# The rest is optional, and works as above.
person-attribute = "uid"                    # usually the NameID says who someone is
groups-attribute = "groups"
entity = "fae"                              # if the provider needs another entity ID
domain = "example.com"
passwords = false
```

Changes count right away. Get the metadata again when the provider changes its certificate. People
start at Fae's sign-in page. Starting from the provider's list of apps doesn't work.

### Certificates and smart cards

People can sign in with a personal certificate from an authority that you trust. Write
`/etc/fae/certificates.toml`:

```toml
authorities = "/etc/fae/people-ca.pem"      # who vouches for people
revoked = ["/etc/fae/revoked.pem"]          # lists of certificates that don't count any more

# The rest is optional, and works as above. Groups are the certificate's organizational units.
person = "common-name"                      # or "email", or "principal-name" from Active Directory
domain = "example.com"
passwords = false
```

The account `fae` has to be able to read the authorities. Restart it with `systemctl restart fae`
after changing them. New lists of revoked certificates count right away. Keep them current,
because nobody gets in with a certificate once a list is too old.

Browsers offer the certificates that they or the system know, also from smart cards. Fae's own
client takes a PEM file or a smart card:

```sh
fae connect --certificate zoe.pem fae://server
fae connect --smart-card fae://server
```

Smart cards need [OpenSC](https://github.com/OpenSC/OpenSC), or the PKCS #11 library of the card's
maker: `--smart-card=/usr/lib/library.so`.

On macOS and Windows, `--my-certificate` uses the certificates in your keychain or Windows' own store, and
on the smart cards that the system knows.

### Kerberos

People who have signed in to Active Directory, FreeIPA or another Kerberos realm don't have to type
anything. Write `/etc/fae/kerberos.toml`:

```toml
realm = "EXAMPLE.COM"

# The rest is optional.
keytab = "/etc/fae/fae.keytab"              # usually /etc/krb5.keytab
passwords = false

[[accounts]]                                # without any, zoe@EXAMPLE.COM gets the account zoe
person = "zoe@EXAMPLE.COM"
account = "ec2-user"
```

The computer needs a key for the service `HTTP/` and its full name. People have to use that name in
the address:

```sh
fae connect --kerberos fae://server.example.com
```

On Linux and macOS, get a ticket with `kinit` first. Windows has one if you signed in to it with your
organization's account.

Browsers only send tickets to computers that their settings allow. In Chrome that is the policy
`AuthServerAllowlist`, and in Firefox it is `network.negotiate-auth.trusted-uris`.

### Managed computers

A policy can ask that people use a computer that your organization manages. Fae doesn't ask the
computer itself, because a changed client could lie. It relies on a certificate that your device
manager gives to managed computers, or on what your sign-in provider says. Write
`/etc/fae/devices.toml` with either or both:

```toml
authorities = "/etc/fae/devices-ca.pem"     # who gives certificates only to managed computers
revoked = ["/etc/fae/devices-revoked.pem"]  # optional: lists of certificates that don't count any more

claim = "managed"                           # part of the provider's ID token, or a SAML attribute
values = ["true"]                           # optional: any of these counts
```

Then require it in `/etc/fae/policy.cedar`:

```
@id("managed-only")
@message("Use a computer that Example Corp manages.")
forbid (principal, action in [Fae::Action::"start", Fae::Action::"join"], resource)
unless { context.managedDevice };
```

Browsers offer the certificate if the system knows it. Fae's own client takes a PEM file with the
certificate and its key:

```sh
fae connect --device-certificate laptop.pem fae://server
```

On macOS and Windows, `--managed-computer` takes it from where device managers put it. You need the right to
use its key, which the device manager gives.

- The certificate is checked each time that someone connects. To shut out a computer, revoke it.
- What the provider says lasts until the person signs in again, at most 24 hours.
- A connection has one certificate. If people also sign in with one, it has to be from an authority
  in both files.
- Only the managed service can tell. Links from `fae share`, and SSH, never count as managed.
- The account `fae` has to be able to read the authorities. Restart it with `systemctl restart fae`
  after changing them.

### Removing people

Someone who is removed at the provider, or whose certificate is revoked, can come back for up to 24
hours after they signed in. This stops it now:

```sh
sudo fae service sign-out zoe       # their name at the provider, or their account
```

Someone who signed in with a password has to sign in again after 24 hours without using it, after 7
days in any case, and as soon as the password changes or is locked. For accounts from a directory
such as Active Directory, Fae can't see that, so use `sign-out` too.

Neither ends their desktops, or closes connections that are open. `loginctl terminate-user zoe` ends
everything that runs in the account.

## Checking a GPU

`fae probe` reports what this machine's GPUs claim they can render and encode. Add
`--json` for machine-readable output.

The Linux side is tested on Ubuntu 24.04 and Rocky Linux 8 without a GPU, and on one
real GPU: an NVIDIA Tesla T4 on Rocky Linux 8, where every format it claimed, including
4:4:4, passed the check below ([results](docs/results/nvidia-t4-rocky8.json)). It has
not been run on a real AMD or Intel GPU yet, so don't rely on what it says about one. A binary built on a newer distribution does not start on RHEL 8: build it there.

`fae probe --sessions` also counts how many videos an NVIDIA GPU can encode at once.
Consumer cards have a limit set by the driver. It opens sessions until the driver
refuses, so don't run it while something else is starting to encode.

On a Linux machine with a GPU, this encodes one second of video for every format the
probe lists, decodes it and checks that 4:4:4 and 10-bit are real. It needs FFmpeg
(6.0 or later for 4:4:4 on AMD and Intel):

```sh
cargo build --release
scripts/check-encoders.py --json results.json
```

To repeat the Rocky Linux 8 tests with Docker:

```sh
docker run --rm -v "$PWD:/src:ro" rockylinux/rockylinux:8 /src/scripts/test-rocky8.sh
```

## License

Fae is licensed under [Apache-2.0](LICENSE).
