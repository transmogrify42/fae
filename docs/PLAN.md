# Project: Fae

Help me build Fae, an open-source, GPU-accelerated virtual desktop system
written in Rust. It's an alternative to Amazon DCV (formerly NICE DCV).
It's non-commercial. The priority is that it's easy for people to install
and use.

## First task: create the repo
Create github.com/transmogrify42/fae as a public repo, using the `gh` CLI or
whatever GitHub access you have. If it already exists, stop and tell me what's
in it. Don't overwrite anything. If you don't have access, tell me what to set
up.

The first commit should contain:
- `README.md`: what Fae is, its goals, and that it's at an early stage and not
  usable yet
- `LICENSE`: the full Apache 2.0 text
- `docs/PLAN.md`: this plan
- A Cargo workspace with `fae-server`, `fae-client`, `fae-protocol` and
  `fae-cli` as minimal crates that compile. `fae-cli` builds the `fae` command.
  Set the license and repository fields in each Cargo.toml.
- `crates/fae-protocol/LICENSE`: the full Apache 2.0 text
- `.gitignore`, `deny.toml`, and a GitHub Actions workflow that runs the build,
  tests, `cargo fmt --check`, `cargo clippy` and `cargo deny`

Make sure it builds before you push. Then review this plan with me before
writing any features.

## Decided
- Name: Fae. Command: `fae`. Packages: `fae-server`, `fae-client`,
  `fae-protocol`, `fae-cli`.
- Repo: github.com/transmogrify42/fae
- Language: Rust.
- License: Apache 2.0. The `fae` program contains x264, so as a whole it is distributed
  under GPL-3.0-or-later. `THIRD-PARTY.md` lists the code from other projects.
- Written from scratch. Selkies can inspire the design, but don't copy its code.
- Real virtual desktops, not just screen streaming.
- A native client is required, not only a browser. Browsers keep some keys for
  themselves, such as Ctrl+W, which makes Emacs painful to use.
- Hosts: Linux on Wayland, Linux on X11 (including RHEL 8), macOS, Windows.
- GPUs: NVIDIA first. AMD and Intel follow in Phase 11, before the first release, with
  equal support. Sharing one GPU between several virtual sessions is required on all
  three.
- No GPU: Fae still has to work well, with the desktop drawn and encoded on the CPU.
  Target: 1080p at 60 fps.
- Apps inside a Fae session get real GPU acceleration. In particular, Chrome
  running inside Fae must be GPU-accelerated, so websites can use WebGL and
  similar features.
- Full 4:4:4 color is required, on all three GPU vendors and in both clients.
- Multi-user is required: two or more clients connected at once, all able to
  work, on separate desktops or together on the same one.
- Single sign-on (SSO) is required.
- Two clients: a desktop client and a browser client.
- Every practical encoder is available as an option, hardware and software,
  including x264 and x265.
- Goal: match DCV's features, then go further.

## Fae and Selkies
Checked December 23, 2026, from the Selkies website, docs and parts of its source.
Nothing was run, so its speed and bandwidth figures are its own claims.

Selkies already has:
- A headless Smithay compositor, with frames going from GPU to encoder without a copy.
- Nothing sent while the screen is still, sharpening when motion stops, 4:4:4, 10-bit.
- `selkies session`, which starts a desktop as an ordinary user, with no root or
  systemd. Its docs say it runs on systems as old as RHEL 7.
- Audio, microphone, webcam, clipboard, files, printing, gamepads and shared sessions,
  all in the browser.

What Fae adds:
- Native clients for Windows, macOS and Linux. Selkies has only the browser, which
  keeps keys such as Ctrl+W in an ordinary tab. A page can ask for them only in full
  screen, and only in some browsers.
- A managed service for many people, with SSO, Cedar policies and an administrator's
  view. None was found in the Selkies docs.
- Windows and macOS hosts.
- Connections over SSH and QUIC.
- 4:4:4 as two streams, for GPUs that can't encode it directly.

Ideas to use, with our own code:
- Run Chrome as a Wayland app where the desktop allows it.
- Supply app settings through the launcher or default settings, so users change
  nothing and their own choices still win.
- Show which encoder, capture method and decoder are in use, and why.

## One service
`fae start` starts the Fae service if none is running, and then a desktop in it. The service is the
same whoever runs it:
- Run by a person, it needs no root and no administrator, and starts desktops only as that person.
  They are its administrator.
- Run by an administrator, it starts desktops for many people, each under their own account.

Identities, Cedar, groups and settings work the same way in both. There is no separate daemon to learn.

### The first `fae start`
- It asks how the person wants to sign in, in this order: OAuth, PKI, username and password, SSH key.
  Then it asks only for what that needs, such as the provider and client ID, or the certificate
  authority and the person's DN.
- It asks once and remembers the answers. It asks nothing if an administrator has set Fae up.
- It starts the kind of desktop that the person already runs, without asking. If they run none and
  several are installed, it asks once.
- It doesn't tell people what they know, such as their username. Its words are OAuth and PKI.
- It ends with what was started and how to connect, such as `fae server:32`.

### Connecting
`fae server:32`, or `fae connect server:32`, goes straight to that computer, on port 8032: 8000 plus
the number. So two people can each run their own Fae on one server. SSH is only used for addresses that
start with `ssh://`. Nothing falls back to it.
1. **Who is it?** A computer that has a credential is recognized. Others sign in, in one of the ways
   that are set up.
2. **What may they do?** Cedar decides. Owners can do everything in their desktops by default, and
   nobody else gets in. An administrator's policy restricts everyone, owners too, and Fae then says so.
3. **Does the desktop have a password?** This is an optional extra layer, and never replaces the
   identity. Everyone enters it, owners too, each time they connect, but not after a short loss of
   the network.

### Identities
- With OAuth and PKI, the provider or the authority vouches for people, so Fae doesn't need to know
  them in advance. Someone can be allowed before they have ever signed in.
- With usernames and passwords, and with SSH keys, Fae keeps the users. An SSH key identifies someone
  without a connection through SSH.
- People are known by their OAuth account, the DN of their certificate, their username or their key.
  The same name from two ways means two people, unless an alias joins them.
- An alias is a name for one or several identities of one person. They then have the same desktops and
  permissions. Only administrators make them, and they can't take a name that is in use. The audit log
  has the whole identity too.
- Fae has its own groups, with any identities and with groups from the provider in them.
- Someone without an identity is a guest. Guests get in only if they are allowed.

### Permissions
- Cedar policies express them all. Nobody has to write one for a simple setup: `fae allow andy`, or the
  same in the app, is enough. An administrator's policy always wins.
- Fae can block anyone itself, also if the provider still vouches for them: a person, an alias or a
  group. That ends their connections at once, and wins over everything that allows them.

### One-time links
- `fae url` makes a link that identifies its holder as the person it was made for. It works on a
  computer without any credentials.
- Opening it uses it up, and gives that computer a credential for this one desktop. With it, the
  person can always come back to that desktop from there, but it doesn't open any other.
- People make links for themselves. Only an administrator can make one for someone else, and the
  audit log says who made it.
- Policies, blocks and the desktop's password still apply. A policy can forbid these links.
- `fae share` makes a link for a guest.

### Managing it
The console and the commands change the same settings files, which people can also edit themselves.
- Users: who Fae keeps, and who has signed in through OAuth or PKI. `fae user`, `fae group`,
  `fae alias`, `fae allow`, `fae disallow`, `fae block` and `fae unblock`.
- Authentication: what is on, and its settings. `fae auth list`, `add`, `test` and `remove`. A new way
  is tested before it is turned on, and the last one that lets an administrator in can't be removed.
- Changing users and authentication is a permission of its own, apart from ending desktops.

### Desktops
- A desktop can have a name: `fae start :work`, then `fae stop work`. Names belong
  to a person, so `work` is short for `jdf/work` and two people can both have one. The
  full name is for reaching someone else's desktop, where that is allowed. With the
  managed service, `fae` asks it which desktop a name means; without it, `fae` looks at
  the person's own desktops. `fae myserver:work` connects by name.
- `fae start :32`, or just `32`, picks the display number. If a desktop is already open
  there, such as the main one on `:0`, Fae shares it. Otherwise it creates one. It
  prints which it did.
- The port is 8000 plus the display number, so `:32` listens on 8032. QUIC and HTTPS
  use the same number. `--port` picks another one, for `fae start` and `fae connect`,
  and a setting can make it permanent. If the chosen port is taken, Fae stops and says
  so. `fae start` prints the port. The managed service listens on 443 by default.
- `fae stop` ends a desktop that Fae created. For one it only shares, it ends the
  sharing and leaves the desktop running.
- It keeps running after they disconnect or log out, where the machine allows that.
- `fae start host:32` on another computer isn't built.

## Ease of use (proposed)
- One package and one command to get a working server.
- On Linux, Fae also comes as a single executable: download `fae`, run `fae start`.
  It needs no root, installer, container or Python. The desktop itself and the GPU
  driver come from the computer.
- Good defaults: Fae detects the GPU and picks the encoder by itself. Every
  choice can be overridden.
- SSO is optional and belongs to the managed service.
- Clear errors that say what is missing and how to fix it.

## Code and design standards
- All code follows SOLID, KISS and DRY. Where they pull apart, prefer the simpler
  code: no interface or abstraction before something needs it.
- Every graphical interface (desktop, browser, phone and tablet clients, and the
  admin console) is professional and designed with the care and vision Jony Ive
  brought to his work: every detail considered, and nothing on screen that doesn't
  earn its place. This is about that care, not about copying Apple's look.
- Native clients feel native on each system. They follow its conventions for
  controls, menus, keyboard shortcuts, windows, fonts, and light and dark mode, so
  the Windows, macOS, Linux, phone and tablet clients need not look the same.
- Design never costs accessibility or clear error messages.

## GPU acceleration inside the session (proposed acceptance test)
In a virtual session with no monitor attached, on NVIDIA, AMD and Intel:
- chrome://gpu shows hardware acceleration for compositing, rasterization
  and WebGL.
- The WebGL renderer is the real GPU, not SwiftShader or llvmpipe.
- It works from the normal Chrome launcher, with no special flags or wrapper.
- Chrome's sandbox stays on.
- Two users can do this at once on one GPU.
- WebGPU and hardware video decoding work inside Chrome.

## Multi-user
Both of these are required:
- Separate desktops: two people connect to one server at the same time, each
  with their own desktop, sharing the GPU.
- Same desktop: two people connect to one session at the same time, and both
  can see it, type and use the mouse.

Proposed acceptance test for a shared desktop:
- Two clients on different machines, both given control, work in the same
  session. Either can type and click at any time without taking turns.
- Each person can see who else is connected and where their pointer is, in both
  the desktop and browser clients.
- When a desktop has a password, nobody can join without it, the owner included.
- One client joining, leaving or having a slow connection doesn't interrupt
  or slow down the other.
- The session owner decides who can join and whether they can control or only
  view, and can remove someone at any time.
- A view-only client cannot type, click or change anything in the session, even
  if it is modified to try.

Control and view-only access:
- Each person joins with either control or view-only access. The owner picks
  which when inviting them. The proposed default is view-only.
- A view-only person can ask for control. The owner can grant it or take it
  back at any time, without anyone reconnecting.
- Several people can have control at once.
- The server enforces this, not the client. Input from a view-only client is
  dropped in the session process.
- Clipboard, file transfer, microphone and device access are separate
  permissions, all off for view-only people by default. See Policies.
- The owner is warned that anyone with control
  acts as the owner, with the owner's files and logins.

Who the owner is:
- A desktop belongs to the OS account it was started under. The login service
  records this when it creates the session, and only it can change it.
- The server decides who is the owner from the sign-in, never from what the
  client claims. It compares the account's user ID, not its display name.
- Knowing the password of a desktop never makes someone the owner. It comes on top of who
  they are, and the owner enters it too.
- The login service gives the session process a signed, short-lived, single-use
  statement of who is connecting and what they may do.
- One owner can connect from several devices. The list shows each device.
- To reconnect without signing in again, a client may keep a token that expires
  and can be revoked. The desktop client stores it in the system keychain.
- Administrators aren't owners. They can end a session, but join a desktop as
  themselves.
- People sharing one account can't be told apart. By default, Fae refuses to map
  several SSO identities to the same local account.
- On Windows and macOS, when Fae attaches to an existing desktop, the owner is
  whoever is logged in to it.

Who is connected:
- Both clients show a list of everyone connected, including view-only people. It
  shows each person's name, whether they are the owner, whether they have control
  or are viewing, and the color of their pointer.
- The list updates right away, with a short notice when someone joins or leaves.
- Names come from the signed-in account, so nobody can pose as someone else.
- Nobody can be connected without appearing in the list, administrators included.
- The owner can change someone's access or remove them from the list.

Desktop password:
- The owner can set, change or remove a password on their desktop at any time.
  Others need it to join. The owner doesn't.
- It is an extra check on top of signing in to Fae, not a replacement for it. It
  is separate from the owner's account or SSO password.
- It only lets someone in. They still get the access the owner chose for them, or
  view-only if the owner chose nothing.
- With a password set, any signed-in Fae user who knows it can join. Without one,
  only people the owner has invited can join.
- Changing the password doesn't disconnect people already in the session. The
  owner is offered the choice to remove them.
- The server stores only a salted hash made with a well-reviewed library, never
  logs the password, and limits repeated wrong guesses.

Design:
- Input: one real cursor, with everyone else's pointer drawn as a labeled
  overlay. True multi-cursor support confuses many apps.
- Video: clients share one encoded stream when they use the same format,
  resolution and color mode. Fae adds another stream only when a client can't
  decode the shared one or can't keep up with it, up to a limit per session.

## Single sign-on
- Support OpenID Connect first, so Fae works with providers such as Keycloak,
  Zitadel, Okta, Microsoft Entra ID and Google. No provider is built in or required.
  SAML, and Kerberos or Active Directory, are supported too.
- Use the provider's own login page, including its multi-factor login. Fae
  never sees the user's SSO password.
- The desktop client signs in through the system browser.
- SSO only proves who someone is. To have a desktop of their own, they must already
  have an account on the machine, local or from a directory such as Active Directory
  or LDAP. Fae uses that account as it is and never creates one.
- On a machine with no directory, such as a cloud server that only has `ec2-user`, SSO
  users can share an existing account. An administrator's rule says which people or groups may create a
  desktop, and which existing account it runs as.
- Several people can map to one account. Each gets their own desktop, which belongs to
  the person who signed in, and the audit log names that person. They still share the
  account's files and settings and can reach each other's programs, so the
  administrator is told this when setting it up.
- Someone who only joins another person's desktop needs no account on the machine.
- Map each SSO identity to that account, with groups deciding who can
  log in, who can administer and who can join shared sessions.
- Use well-reviewed libraries for authentication. Don't write our own crypto
  or token validation.

## Certificates and smart cards
- Every connection is encrypted with TLS 1.3, including on the local network. There
  is no option to turn it off.
- Administrators can use a server certificate from their own certificate authority.
- People can sign in with a personal certificate, from a file, the computer's
  certificate store or a smart card. The server trusts only the authorities the
  administrator chose, and refuses expired and revoked certificates.
- A certificate maps to a local account by the same rules as an SSO identity, and
  policies can require one.
- This is separate from smart card redirection, which lets apps inside the desktop
  use the card.

## Linux sessions
- `fae start` runs inside the login the user already has.
- The managed service opens each session through PAM and systemd-logind, for user
  services and clean shutdown. Fae doesn't need GDM, which can keep running for a physical monitor.
- Start with one Fae session per person signed in, even when several people share an
  account. Linux gives an account one runtime folder and one set of user services, so
  Fae must keep sessions of the same account apart. Some desktops and apps, such as
  GNOME and Chrome, may still refuse to run twice for one account. Test this.
- Each session has its own X access key, so other local users can't connect to it.
- Fae starts the desktop, shows it and passes input to it. Everything inside,
  including screen savers and lock screens, belongs to the desktop and the user.
- Fae's own sign-in controls who can connect, and nothing else.

Proposed acceptance test for sign-in: a user signs in through a test identity provider,
such as Keycloak, from both clients and lands in their own desktop, running as
the right OS user, without typing a second password. Removing their access at
the provider stops new logins.

## Policies
Permissions are decided by policies written in Cedar, an open-source policy
language with a Rust library (`cedar-policy`, Apache-2.0). Simple installs never
need to write one: Fae ships default policies, and the clients offer ordinary
switches for common choices.

How it works:
- Each action is separate: create a desktop, join, view, control, clipboard copy out, clipboard
  paste in, file upload, file download, audio out, microphone, webcam, printing,
  screenshot, recording, and each
  kind of device.
- Policies can require proof that the person's computer is managed and up to date.
  The proof comes from a device manager or the sign-in provider, because a modified
  client could lie. Policies can also require that the client blocks screen
  capture, which refuses clients that can't, such as browsers.
- Policies can use the user, their groups, their role in the session (owner,
  control or view-only), the desktop, the client type and the network they
  connect from. They can also use the local time and details from the directory, such
  as a person's office, and compare them with the machine's.
- Administrators can limit how many virtual desktops run at once on a machine. The
  managed service gives each request to create a desktop two counts, the machine's
  desktops and the person's own, so a policy can limit either, for everyone or by group.
  There is no limit unless an administrator sets one.
  - At the limit, `fae start` refuses and says what the limit is. Desktops that are
    already open keep running, even if the limit is lowered.
  - It counts requests one at a time, so two at once can't both take the last place.
  - It covers desktops started through the managed service. Someone with a login could
    still run their own copy of `fae`, so a hard limit also needs the system's own limits.
- Administrators write the server's policies. Owners can restrict their own
  desktop further, but can't allow what an administrator forbids.
- The server decides and enforces. Clients only show what is allowed.
- Anything not allowed is denied, and forbid beats permit. Cedar skips a policy
  that fails while being evaluated, so a broken forbid could let something
  through. Fae therefore denies the action if any policy reports an error.
- Policies are checked against a published schema when loaded. If a new version
  is invalid, Fae keeps the last good one and says what is wrong.
- Changes apply to connected sessions without a reconnect.
- `fae policy check` validates policies. `fae policy test` shows whether a given
  person could do something, and which policy decided it.

Clipboard bridge:
- The clipboard is shared between the person's own computer and the Fae desktop,
  when policy allows it.
- Copying out of the desktop and pasting into it are separate actions, so one can
  be allowed without the other.
- Policies can also limit the content type (text, rich text, image or files) and
  the size.
- Default: the owner can use both directions. Other people with control get
  neither until allowed. View-only people get neither.
- In a shared desktop, each person's clipboard is checked separately. One
  person's local clipboard is never sent to the others automatically, but
  anything pasted into the desktop can be seen by everyone who can use it.
- When something is blocked, the client says so and why. The audit log records
  the action, type and size, never the content.
- The browser client is more limited. Browsers require a secure page, and Firefox
  and Safari require a user action for each paste, so syncing can't be fully
  automatic there.
- Policies control Fae's clipboard, not every way data can leave. Someone who can
  see the screen can still photograph or retype it.

Example: engineers who own their desktop can paste anything in, but copy out only
text up to 1 MiB.

```cedar
permit (
  principal in Fae::Group::"engineering",
  action in [Fae::Action::"clipboardCopyOut", Fae::Action::"clipboardPasteIn"],
  resource
) when { context.role == "owner" };

forbid (
  principal,
  action == Fae::Action::"clipboardCopyOut",
  resource
) when { context.contentType != "text" || context.sizeBytes > 1048576 };
```

Proposed acceptance test, in both clients: with this example loaded, text copies
out, an image doesn't, and an image pastes in. A modified client can't get around
it. Changing the policy takes effect without reconnecting.

## 4:4:4 color
Proposed acceptance test, on NVIDIA, AMD and Intel hosts, in both clients:
- A test image with one-pixel red, blue and green lines and small colored text
  shows no color bleeding.
- Color survives the whole path: capture, conversion, encoding, decoding and
  drawing. A 4:4:4 stream that gets reduced to 4:2:0 at any step fails.

Ways to get there, best first (verify each on real hardware):
1. Native 4:4:4 hardware encoding, where both the server's encoder and the
   client's decoder support it. H.265 is the likely format.
2. Split each 4:4:4 frame across two 4:2:0 streams and recombine them on the
   client's GPU, similar to AVC444 mode in Microsoft's RDP. This should work
   on any GPU and in the browser, so it's the likely answer for AMD.
3. Software 4:4:4 encoding with x264 or x265, as a last resort.

Fae picks the method by itself and shows the user which one is active. The
user can choose 4:2:0 to save bandwidth, but Fae never drops to it silently.

## What "virtual desktop" should mean (proposed)
- Each user gets their own desktop, with no monitor attached.
- It keeps running after a disconnect, and the user can reconnect.
- Several users share one server and its GPUs, where the OS allows it.
- Expected limits: separate desktops on Windows need Windows Server with RDS
  licensing. On macOS, plan on one main session. Two people sharing the same
  desktop should still work on both.

## DCV features to match
- Multiple sessions per server, GPU sharing, session management API
- Multiple monitors, high resolution, dynamic resizing
- Adaptive streaming over QUIC, with an HTTPS fallback
- Audio in and out, webcam, clipboard, file transfer, printing
- Keyboard, mouse, touch, stylus, gamepad
- USB, smart card and WebAuthn redirection
- Shared sessions with per-user permissions
- TLS encryption and pluggable authentication
- Sharpening to fully lossless when the screen is still
- A gateway: one address in front of many servers
- Time zone, web link and printer-settings redirection
- Surround sound, and audio kept in sync with video
- Connection files, and an extension SDK

## Going further than DCV
- Multiple monitors in shared desktops, which DCV turns off while collaborating
- A live quality panel: delay, encoder, color mode and what is limiting quality
- Single-app windows: a remote app appears as a normal local window
- HDR, watermarks, and phone and tablet clients
- Moving a desktop between devices without losing anything open
- Upscaling on the client's GPU, so slow links can send a smaller picture that
  still looks sharp. Fae shows when it is on, and it never replaces 4:4:4 silently.
- Some device support in the browser client, through WebUSB and WebHID
- Session recording, with optional time travel: scroll back through a session and
  search the text that was on screen. It is off until turned on, and everyone
  connected sees when it is on.
- Following someone's view and drawing on a shared screen
- AI agents that join as named participants, limited by Cedar policies, shown in
  the list of connected people, and stopped by the owner at any time
- Picking up the desktop already open on a physical Linux machine
- Desktop pools, templates, containers and Kubernetes, and a web admin console

## Running it safely
- Audit log: who joined, who had control, which files moved and which actions a
  policy blocked.
- Limits: idle timeouts, plus CPU, memory and GPU limits per user where the OS
  and drivers allow.
- Updates: signed packages, and a way to update without losing desktops.
- Accessibility: screen readers, scaling and full keyboard use in both clients.

## Release scope
Everything in this plan is in the first release. Nothing is put off to a later
version. That includes all four host systems, all three GPU vendors, both clients,
phone and tablet clients, the gateway, every sign-in method, device redirection,
recording, single-app windows, HDR and watermarks.

The phases below are about what depends on what, not about what matters more.
Development builds are published along the way so people can test, and are clearly
marked as unfinished.

## Encoders
- Formats: H.264, H.265 and AV1. Negotiate format and color mode per client,
  and only offer what the client can decode.
- Hardware: NVENC, VA-API, and the native options on Windows and macOS.
- Software: x264, x265, and SVT-AV1 or similar.
- All encoders sit behind one interface, so adding one doesn't affect the
  rest of the server.
- Default to a hardware encoder. Use fast H.264 when only the CPU is
  available. Treat x265 as opt-in, because it is CPU-heavy for live desktops.

## Network: LAN and WAN
There is one adaptive system, not separate LAN and WAN modes. Fae measures delay,
loss and bandwidth for each client all the time and adjusts, because a connection
can change mid-session and a shared session can have both kinds of client at once.

- Fast LAN: aim for the lowest delay. Send each frame immediately, buffer as
  little as possible, and use a high bitrate and frame rate.
- WAN: aim to stay responsive. Keep bitrate below what the link can carry so
  queues don't build up, skip outdated frames instead of resending them, and
  recover from loss without large full frames where the encoder allows it.
- On every link: draw the pointer on the client so it feels immediate, send
  nothing when the screen is still, then sharpen the still image.
- When bandwidth is short, lower the bitrate first, then the frame rate. Never
  drop from 4:4:4 to 4:2:0 silently.
- One slow client must not lower quality for others in the same session.
- Input and control messages take priority over video, and file transfers come
  last.
- The user can override this with a preset (automatic, lowest delay, best
  quality, low bandwidth) and a bandwidth limit.
- Test every phase on simulated links as well as a LAN: added delay, packet
  loss, limited bandwidth and a mid-session change. Set number targets for
  input-to-screen latency on each before Phase 3.

People reach a server behind NAT or a firewall through the Fae gateway, SSH, a
direct port or their own VPN.

SSH tunnel:
- The same Fae protocol can run inside an SSH connection. `fae connect ssh://host`
  uses the SSH already installed, so existing keys, settings and jump hosts work
  and no Fae port needs to be open.
- The SSH login proves which OS account is connecting, so there is no second
  sign-in and the owner goes straight to their desktop.
- Browsers can't use SSH themselves. `fae tunnel` opens the connection and gives
  the browser a local address.
- SSH runs over TCP, so it is slower on lossy links. QUIC stays the default, and
  the client shows when SSH is in use.
- SSH could bypass SSO, so Cedar policies can refuse it. Fae asks the administrator
  to decide when SSO is turned on.

## Architecture
- One unprivileged process per session runs the desktop, handles capture and accepts
  several clients. `fae start` runs it directly.
- The optional managed service is a small privileged program that handles login and
  starts that same process as the right user.
- Encoding runs in the desktop's process. When an encoder reports a failure, the CPU takes
  over. A process of its own would also survive a crash inside the encoder's library, but
  the desktop draws with the same driver, so it would still depend on it. If crashes
  happen in practice, look at this again.
- Authentication is a pluggable part of the login service, with local (PAM)
  login and OpenID Connect as the first two options.
- Session creation, capture and input are separate interfaces. Each OS backend
  reports what it supports, because Windows and macOS mostly attach to an
  existing desktop. Input events carry which client they came from.
- Linux: one headless compositor of our own that accepts GPU buffers (DMA-BUF).
  X11 desktops run inside it through full-screen Xwayland. This gives one capture
  path and avoids relying on DRI3 in a virtual X server, which KasmVNC's
  documentation says NVIDIA's closed driver lacks. It works on
  NVIDIA (see `docs/results/desktop-t4-rocky8.md`) and is unproven on AMD and Intel. The fallback is headless Xorg.
- Wayland desktops should run the same way: as one full-screen window inside our
  compositor, with as little code for any particular desktop as possible. Sway and KDE do
  this. Only a desktop that can't do it gets a separate backend, using PipeWire for
  capture. That is GNOME, since version 50.
- Windows: virtual display driver plus Desktop Duplication.
- macOS: ScreenCaptureKit plus VideoToolbox.
- Desktop client: Rust, for Windows, macOS and Linux, with hardware decoding.
  It carries what browsers can't, such as full USB and smart card redirection,
  system keyboard shortcuts and better multi-monitor support.
- Browser client: WebCodecs decoding in a worker, drawn with WebGPU or WebGL.
- The first encoder is x264 and the first decoder `rusty_h264`, both built into `fae`, because
  H.264 works everywhere. AV1 is for slow connections. H.265 and JPEG XS were measured in
  Phase 11 and left out.
  `rusty_h264` decodes the same pictures as OpenH264, in 4.7 instead of 7.2 ms at 1080p.
- Messages use Cap'n Proto, for control and video alike. Its libraries for Rust and
  TypeScript read each other's messages, and a 500 KB frame sent in one piece can be
  read without copying it. The TypeScript one, `capnp-es`, is young (0.0.17), so pin its
  version and test it against the Rust one.
- Both clients share `fae-protocol`. Use QUIC for the desktop client and
  WebTransport for the browser. Where UDP is blocked, both fall back to real HTTPS
  carrying a WebSocket, so firewalls and company proxies treat it as web traffic.
- The managed service uses port 443 for this by default. An ordinary user can't open
  port 443 on Linux, so `fae start` uses a higher port, or SSH.
- Two-stream 4:4:4 is a core part of the protocol. Both halves of a frame carry
  the same frame ID and are shown together. Each picture also says which blocks have color
  details that are out of date, so those are never mixed with a newer picture.

## Risks to check early
- AMD's AMF documentation lists only 4:2:0 encoding. NVIDIA documents H.264 and
  H.265 4:4:4 encoding on Pascal and later, and Intel documents H.265 4:4:4 on
  Ice Lake and later. None of this has been tested. `fae probe` should report it.
- Hardware 4:4:4 decoding varies by client GPU, OS and browser. Test it.
- The two-stream 4:4:4 method uses extra encoder capacity, and both halves of
  a frame must be shown together. Measure the cost and check for artifacts.
- Window managers that rely on GLX features NVIDIA leaves out under Xwayland can
  crash. Xfce's does unless started with `--vblank=off`.
- Chrome may fall back to software rendering inside Xwayland, or have trouble
  with its GPU sandbox. Test this on each vendor before settling the Linux
  design.
- Browsers need trusted HTTPS for WebCodecs and WebTransport, which works against
  a one-command setup. Find a simple way to handle first-run certificates.
- RHEL may not ship the Mesa VA-API drivers AMD needs for video encoding.
  Confirm this on RHEL 8.
- Each GPU can only encode so many streams at once, and NVIDIA consumer cards
  have a driver-enforced cap, documented as 12 sessions per system in Video
  Codec SDK 13.1. Two-stream 4:4:4 and several clients per
  session both use this up faster. `fae probe` should report the limit where
  it can, and Fae should fall back to another encoder when it's reached.
- One heavy user can slow down everyone else on a shared GPU. Find out what
  per-session limits each vendor's driver supports.
- With SSO, the OS never receives the user's password. That can leave desktop
  keyrings locked and break network home folders that need a Kerberos ticket.
  Find out how to handle this on each host OS.
- Linux binaries must run on RHEL 8 (glibc 2.28). Check that current Chrome
  still supports RHEL 8 too.
- Licenses: dependencies must be permissive, except x264. Flag GPL, LGPL,
  "GPL 2.0 only" and proprietary code. Never ship an FFmpeg build made with
  `--enable-nonfree`. Keep GPL and LGPL code out of `fae-protocol`. Run
  `cargo deny` in CI.
- Selkies covers much of what Fae plans for a single Linux desktop. Fae's value rests
  on what it adds (see "Fae and Selkies"), so don't leave those parts until last.
- One large first release means a long time before anyone can rely on Fae, and
  design mistakes found late cost more. Development builds and the Phase 2 test are
  there to catch them early.
- Windows display drivers and macOS apps need paid signing accounts. Check the
  requirements and cost early.
- H.264 and H.265 have patent considerations, separate from the code license.
  Raise this before we publish binaries.

## Build phases
All phases are in the first release. Each ends only when its tests pass.

### Rules for every phase

- Fae works as an ordinary user. Something can need more, such as access to a device or a package
  that only an administrator can install, but then it is optional, and everything else works
  without it.
- A phase ends only when all its tests pass on every host and client it covers. Up to
  Phase 10 the GPU is NVIDIA. Code for other vendors isn't blocked, only untested. Failures and skipped tests are listed, never hidden.
- Every pull request runs unit tests, format, clippy, `cargo deny` and
  software-rendered end-to-end tests.
- An NVIDIA machine runs the GPU tests, and AMD and Intel machines join in Phase 11. Results record the
  GPU, driver and OS version.
- Earlier phases' tests keep running, so a later phase can't break them.
- Test links: LAN (1 ms), WAN (80 ms, 1% loss, 20 Mbps), poor (200 ms, 3% loss,
  5 Mbps). Numbers here are proposals.
- Anything that parses network data is fuzz tested. Login, permissions and the
  privileged service get a security review in the phase that adds them.

### Phase 1: `fae probe` and the test lab

- Build: GPU, encoder, 4:4:4 and session-limit report.
- Test: compare each report with vendor tools and a real one-second encode per
  claimed format.
- Test: no GPU, missing driver, two GPUs and no permission each give a clear
  message, not a crash.
- Done when: the report matches reality on NVIDIA, including on RHEL 8.

### Phase 2: Prove the Linux GPU desktop

- Build: throwaway headless compositor with an X11 desktop in full-screen
  Xwayland.
- Test: script Chrome to check the real GPU is used for WebGL, WebGPU and video
  decoding, with the sandbox on and no flags.
- Test: two desktops on one GPU at once, with no crash or software fallback. A quick
  check is enough. There is no long run, because of what it costs.
- Done when: it works on NVIDIA. This was met on December 23, 2026, with settings made
  by hand (see `docs/results/desktop-t4-rocky8.md`). Phase 3 makes them automatic.

### Phase 3: First complete desktop

- Build: `fae start`, `fae list`, `fae stop` and `fae connect`, protocol,
  shared interfaces, Cedar schema, TLS, session password, desktop client, keyboard and mouse, reconnecting. No root and no service.
- Done: `fae start`, `fae list` and `fae stop`, on the GPU and on the CPU, with the
  Xfce setting for NVIDIA.
- Done: `fae connect` with a window, keyboard and mouse, on the same computer, over SSH and
  over QUIC with a link that works once. The CPU encoder and `scripts/benchmark.sh`.
  After an outage the client comes back by itself, as long as its window stays open.
- Done: HTTPS with a WebSocket on the same port, for networks that block UDP. The client
  tries QUIC first and HTTPS a second later. Scrolling text over a simulated 80 ms link
  with 1% loss reaches 59 fps, and 43 fps at 200 ms, 3% loss and 5 Mbit/s. Real TCP slows
  down more after losses than this simulation. Proxies that need CONNECT don't work yet.
- Done: the token for coming back is kept in the system's keychain, so the same link works
  again on that computer after the window was closed. Tested with GNOME's keychain only.
- Done: `fae password` sets a password for a desktop, and `fae connect server:32`
  asks for it. It uses OPAQUE (RFC 9807), so the password never crosses the network, and a
  false server can neither read it nor get in between. After 10 wrong passwords from one
  address, one more is allowed every 30 seconds. For everyone together it is 50, and then
  one every 10 seconds. The password ends with the desktop. Changing or removing it also
  stops all links and tokens from before.
- Done: `fae ssh://host:32` shows the desktop over SSH at once, and switches to QUIC or HTTPS
  within a second if the desktop's port can be reached. The person signs in only once, and
  no typed key gets lost. After that the session no longer needs SSH to come back.
- Done: the desktop takes the size of the client's window, in the units that the client's
  own apps use. On a high-density screen that makes the picture a little soft. Sharp text
  there needs the desktop to draw larger, which each desktop environment sets differently.
- Done: when the network fails while a key is held, the desktop lets go of it after one
  second. Otherwise it would repeat until the connection ends.
- Build: GNOME opens without asking for an administrator's password for a "color managed
  device".
- Build: SSH as a third way to connect, next to QUIC and HTTPS. `fae connect
  ssh://host` uses the system's own SSH, so existing keys, settings and jump
  hosts work, and no Fae port needs to be open.
- Build: the SSH login proves which OS account it is, so there is no second
  sign-in. Cedar policies can see that a connection came over SSH and refuse it,
  for example where SSO is required.
- Tested: from a key press to the changed picture in the client's window takes 32 ms, and
  48 ms at worst, at 1080p over the simulated LAN link. Client and desktop shared 4 CPUs
  without a GPU, and there was no real screen, which adds up to one of its frames.
- Tested: the desktop and its open apps survive when the client is killed, the network
  is cut, and the encoder fails, also ten times in a row. The failures of the encoder
  were made up, on the CPU. With a GPU whose memory was full, a desktop moved to the CPU's
  encoder at its next change of size, and back later.
- Tested on a T4: `fae start` sets up Chrome and Xfce for NVIDIA by
  itself. Fae brings the video driver and libva, and starts Chrome with them through
  scripts that come first in the desktop's PATH and menu. The user changes nothing. Chrome
  then has WebGL and H.264 decoding on the GPU in Xfce. Where the window manager lets windows
  be see-through, such as in GNOME, video is decoded on the CPU, because Chrome would lose the
  GPU otherwise. VP9 is decoded on the CPU everywhere.
- Tested on an RTX 3060: in GNOME on Wayland, Chrome 159 decodes video on the GPU too, and keeps WebGPU and WebGL there. With a
  1080p60 video, all of Chrome uses this much of one CPU, before and now: H.264 36% and 15%, VP9 58% and 11%, AV1 45% and 17%.
  The pictures are the same. A Chrome told to use X11 there decodes on the CPU as before. Not tested: other browsers, two GPUs,
  and Chrome before 140, which Fae asks to use Wayland.
- Build: a CPU encoder first, using x264 and splitting each frame across cores. It works
  on every computer.
- Tested on a T4: NVENC. The picture stays on the GPU from drawing to
  encoding. Without NVENC, or for a size it refuses, the CPU encodes. At 1080p, scrolling text
  has 60 frames/s and a key press takes 13.8 ms to the decoded picture
  ([results](results/streaming-t4.md)).
- Test: 4K with a viewer on another computer, or with a hardware decoder. With both on 4 CPUs it
  has 23 frames/s, and encoding a frame takes 19 ms, which already is too long for 60.
- Tested: on a computer with no GPU and 4 CPUs, a 1080p desktop reaches 60 fps while
  scrolling text and while Chrome plays a 1080p60 video. Fae uses 0.67 of one CPU for the
  video.
- Test: in an X11 desktop on NVIDIA, Chrome has WebGPU and video decoding together. So
  far it gets one or the other, also with nine combinations of flags on a T4: Vulkan, which
  WebGPU needs, turns video decoding off. Chrome's code allows WebGPU next to OpenGL only when it runs
  as a Wayland app, and there it has both. So Fae could show Wayland apps as
  windows in X11 desktops. That is a larger piece of work.
- Done: `fae` as a single executable of 24 MB, from `scripts/build-release.sh`. It runs on
  Rocky 8, 9 and 10 and on Ubuntu 24.04. It uses the computer's own Xwayland, because
  carrying one would mean carrying its graphics and font libraries and all their security
  fixes. On a computer without Xwayland, someone has to install it first, and Fae says so.
- Test: an ordinary user on a machine they don't administer gets from install to a
  working desktop with `fae start` and `fae connect`.
- Done: a first security review, by an AI model that hadn't worked on the code. It found
  that a stranger could use up the server's memory, take all places for newcomers, and
  keep others from using the password, and that a damaged keyboard layout could end the
  desktop. All of these are fixed, and its attacks were repeated to check. A stranger with
  many addresses can still keep newcomers out for as long as they try. People who are
  connected, SSH and the computer itself are not affected. Not covered: the GPU's code,
  and macOS and Windows.
- Tested: damaged data for 15 minutes each, with a fuzzer that starts from real traffic, on
  messages, pictures, web requests and keyboard layouts. Nothing crashed. OpenH264 itself was
  only watched for crashes, not for smaller memory errors. Known problems in the libraries, on
  December 23, 2026: none affects Fae. `deny.toml` says why for the three that come up.
- Tested: wrong passwords, expired tokens and malformed messages are refused. Another
  user of the same computer can't open, list or stop the desktop, or read its files.
- Tested: SSH with keys, an agent, a password and a jump host, with every Fae port
  closed. The user lands in their own desktop. That they can't reach anyone else's needs
  a test with two users.
- Tested: SSH on the three simulated links. Typing takes 16, 98 and 217 ms, as with QUIC.
  The window's title says when only SSH works. Real lossy links will be slower over SSH
  than the simulation, which leaves out how TCP slows down after a loss.
- Tested: a dropped SSH connection leaves the desktop running, and no tunnel process is
  left behind. The same when the client is killed.
- Done: full screen, with Ctrl+Alt+Enter, or Ctrl+Cmd+F on a Mac.
- Tested: Ctrl+W, Ctrl+N, Ctrl+T, Ctrl+Q and Alt shortcuts reach Emacs from a Linux client,
  in a window and in full screen.
- Done: in full screen, shortcuts of the client's own system, such as Alt+Tab and the
  Windows key, also go to the desktop. This works on Linux, tested with Openbox and Sway.
  GNOME may ask the person once whether to allow it, which is not tested.
- Done: the same on Windows, also for Alt+F4. Tested only in Wine, which has no Windows key
  shortcuts of its own. Windows always keeps Ctrl+Alt+Delete, and may keep Win+L.
- Tested: the Windows client in Wine, built on Linux: connecting with a link, typing, colors,
  full screen and resizing. It needs the C++ libraries of MinGW next to it, which a release
  has to include. Not tested on Windows itself.
- Build: the same on macOS, once there is a Mac to try it on. It needs the person's
  permission there.
- Tested: the desktop keeps running when the disk is full.
- Done: the desktop takes over the client's keyboard layout, also when the person switches
  to another one, and options such as Caps Lock as Ctrl. If they choose another layout in
  the desktop's own settings, that one stays until the client's changes. With several
  people connected, the last change counts for all.
- Tested: German, French and US-international layouts type the right characters from a
  Linux client on X11, with AltGr and dead keys. Switching between US and German works on
  X11 and Wayland. Not tested yet: macOS and Windows clients, and desktops that set a
  layout themselves, such as GNOME.
- Done: input methods on the client's own computer, for example for Chinese, Japanese and
  Korean, in the native client and in browsers. The desktop types what they write with 15
  keys that keyboards don't have, about 140 different characters per second. The text shows
  near the last click in browsers and in the window's title in the native client, until it is
  done. This changes the keyboard layout, so it can undo one that someone chose in the
  desktop's own settings.
- Tested: 400 random Chinese characters arrive exactly in xterm and in a GTK app. Pinyin and
  Hangul with IBus on X11 in the native client, and simulated input in Chromium. An input
  method that runs in the desktop works too. Not tested: Wayland, macOS, Windows, other
  browsers with a real input method, and Qt apps.
- Done when: a person can work in it for a full day, and the security review has
  no serious open findings.

### Phase 4: Color, encoders and network

- Build: every encoder, native and two-stream 4:4:4, lossless when still, HDR,
  upscaling, LAN and WAN adaptation.
- Done: two-stream 4:4:4 with the CPU encoder. On average, one-pixel color lines are off by
  1 of 255 instead of 44, and small colored text by 2 instead of 11. What moves for more
  than about 0.1 seconds, such as a video, shares one color between four pixels until it has
  been still for up to half a second. The rest of the screen keeps full color meanwhile.
- Done: with the CPU encoder, a still screen becomes bit-exact, compared pixel by pixel in
  the client's window. After the video is sharp, the original pixels follow as PNG strips
  that cover it. Each block of 16 by 16 pixels stays exact until it changes. After joining,
  a difficult 720p picture is exact in 3 seconds on the simulated local and far links, and
  in 6 on the poor one.
- Tested: on 4 CPUs, Chrome still plays a 1080p video at 60 fps with both. Fae needs 0.97 of
  a CPU for it instead of 0.70. A key press takes 11.6 ms to the decoded picture instead of
  11.1, and as long as before on the slow links.
- Done: `fae connect --less-data` leaves out both, for this person alone. A difficult 720p
  picture then takes 650 KB until it is sharp, instead of 1384 KB until it is exact. The
  window's title says "reduced color" whenever a whole picture has 4:2:0.
- Tested: switching between the three simulated links during a session. Typing and scrolling
  go on, and are as fast as usual on the new link after about a second. On the far link,
  scrolling colored text runs at 53 fps with full color and 54 without, and on the poor one
  at 40 and 53.
- Tested: the two halves of a picture never appear apart. They travel in one message. In 966
  pictures of a desktop that flips between two color patterns, on the far and the poor link,
  none had the brightness of one with the color of the other. Before that, some did on the
  poor link, because there was no room to encode the new color well. Fae now lets four pixels
  share a color until there is, which also makes scrolling there faster, at 48 fps.
- Tested on a T4, for a still picture: both with NVENC. NVENC encodes the first video, and x264
  the second, which needs little. The GPU finds out which blocks have changed. Only when
  color or original pixels are due does Fae copy those rows from the GPU.
- Tested with software OpenGL and x264 in place of the GPU and NVENC: in 227 pictures of
  live desktops the shader found exactly the blocks that had changed, and a still screen
  became exact. While text scrolls over the whole 1080p screen, Fae copies a quarter of it.
- Test: one-pixel color lines and small colored text, compared pixel by pixel
  after decoding, for each encoder.
- Test: all three links, plus switching between them mid-session. Input stays
  responsive and quality recovers.
- Measured, and not built: sending a smaller picture on slow connections. Encoded at 720p
  and enlarged again, a 1080p film at 4 Mbit/s gets 1.8 dB better, a 3D app 3.7 dB worse, and
  scrolling text stays about as bad. It would also blur what is still next to what moves.
- Done instead: x264 uses CABAC and deblocking. The film gets 3.7 dB better at full size, and
  the 3D app 2.6 dB. Scrolling text takes 12% less data at the same quality setting, and typing
  19%. Frame rate and delay stay the same. So does CPU use for those, but
  playing a 1080p video in Chrome takes 14% more.
- Done: `fae connect --limit 5` keeps pictures to 5 Mbit/s, for this person alone. Scrolling
  colored text at 1080p stayed at 56 fps with limits of 5, 2 and 1 Mbit/s, and used 5.0, 2.1
  and 1.1.
- Not built: presets for lowest delay and best quality. Fae already aims for both by itself,
  so they would change nothing. `--less-data` and `--limit` are the ones for low bandwidth.
- Built: `fae start` and `fae list` say when the CPU encodes although there is a GPU, and why.
  Fae tries the GPU's encoder again when the desktop's size changes, unless it failed while
  it was in use.
- Tested with a made-up GPU encoder that fails during a session: the picture stops for
  0.17 seconds, and then goes on from the CPU.
- Done: a viewer that can't keep up, and whose connection carries at most half of what the
  best one does, gets a second video that suits it. The CPU encodes that. It joins the others
  again when its connection is nearly as good, or when nobody else is left.
- Tested: when someone on the poor link watches the same desktop, whoever is on the local one
  keeps 55 fps while colored text scrolls, and 11 ms from a key press to the decoded picture.
  The slow one gets about 40 fps. With one video for both, its picture stopped for one or two
  seconds at a time. The second video takes a third more CPU.
- Test: use up the encoder limit of a real GPU. Fae falls back and says so. A T4 has none
  below 32, so this needs another GPU.
- Left, and what it needs: NVENC with full color for moving pictures, a real encoder limit and
  native 4:4:4 in H.264 and H.265 need the NVIDIA machine. HDR needs a GPU and an HDR screen.
  VA-API, AMD's AMF and Intel need those GPUs, and come later. macOS and Windows clients that
  decode in hardware need such computers.
- Done when: every combination passes or is documented as impossible on that
  hardware, with your agreement.

### Phase 5: Browser client

- Build: WebCodecs decoding, WebTransport with fallback, first-run certificates.
- Test: repeat the Phase 3 and 4 tests in Chrome, Edge, Firefox and Safari, on
  Windows, macOS and Linux.
- Test: `fae tunnel` opens the browser client through SSH from a local address
  that other users of that computer can't use.
- Test: a new user gets from install to a browser desktop with one command and
  no certificate warning.
- Built: the desktop's own port serves the page, and `fae url --browser` prints a link to it.
  It connects with a WebSocket, decodes both videos with WebCodecs in a worker, and draws
  with WebGL. Mouse, keyboard, wheel, pointer shapes, full screen and resizing work, and it
  comes back after a reload or an interruption.
- Measured in Chromium at 1080p without a GPU: 10 ms from key to drawing, and 25 ms until
  software WebGL has finished it, which takes 18 ms for each picture. That also limits
  scrolling to 30 fps. Without drawing it receives and decodes 56 fps. Still pictures are
  exact, and moving ones as good as in the native client.
- Built: `fae tunnel ssh://server:32` shows a link to this computer, without a certificate warning.
  Others here can reach that port but need the link's secret. The page doesn't connect again by
  itself there: once the tunnel has ended, someone else could take its port and pretend to be
  the desktop.
- Built: keys type what they do on the person's own computer. Browsers don't name the layout,
  so the page tells the desktop which character a key has typed when it is pressed, and the
  desktop changes its layout if that differs. Tried with German, French and Russian. Dead keys
  only work in browsers that tell what keys type before they are pressed, and there only
  without Shift.
- Built: without a link, the page asks for the desktop's password and sends it inside the
  encrypted connection. The native client's way, where nobody ever gets the password, would
  add nothing here: whoever pretended to be the desktop would send a page of their own.
- Built: the page asks the desktop for a sign of life when it hears nothing. It notices a
  dead connection after about 11 s, and comes back once that works again.
- Built: `fae start --certificate` takes a certificate that browsers trust, and picks up renewed
  ones. Without one, browsers warn, and no program can change that from the server's side.
  `fae tunnel` is the way without a warning that needs no setup.
- Built: the page uses WebTransport, and a WebSocket where that doesn't work. Browsers accept
  the desktop's own short-lived certificate for it, because the page asks the desktop for its
  hash. So it works with every kind of certificate, but not through `fae tunnel`.
- Measured with scrolling text over real packets that get lost, without drawing: WebTransport
  shows 53 frames/s at 80 ms, 1% loss and 20 Mbit/s, and about 40 at 200 ms, 3% and 5 Mbit/s. A
  WebSocket shows 36 and 2 with what Linux usually does for TCP. So the desktop asks for BBR,
  which gave 21 in the second case, but works only where the system lets everyone use it.
  Opening the page takes 1.5 and 3.3 s there, and 0.2 s on the same computer.
- Built: without a GPU the page draws on the CPU by itself, and only what doesn't show its
  exact pixels already. Text scrolling over about half of a 1080p desktop then has 55 frames/s
  and takes 0.7 of a CPU core in the browser, instead of 29 frames/s and 1.1 with emulated
  WebGL. A picture that changes everywhere takes 14 to 27 ms, so full-screen film won't reach
  60 frames/s this way.
- Tested: Chrome with a real GPU, a T4. The page draws with WebGL at about 60 frames/s, and a
  still picture is exact.
- Left: trying the other browsers.
- Measured: the 55 frames/s without a GPU came from the test, whose text changed only 56
  times per second. With faster text it is 59.5, and one whole CPU core in the browser. Other
  results of 55 for scrolling text have the same cause.
- Test: Fae and Selkies next to each other on the same machine, with the same desktop,
  size, content and links, on the CPU and on a GPU: frames that really reach the screen, delay
  from a key press, CPU use, data and picture quality. Both with their own default settings,
  and the results written down as they are, also where Selkies is better.
- Test: read how Selkies is built and how it captures, encodes, paces frames and recovers
  from loss, and compare that with Fae. Write down where it does better and what Fae should
  learn from it. Ideas may be taken, but never code.
- Done when: all four browsers pass, or you accept a documented browser limit.

### Phase 6: Sharing, sign-in and policies

- Build: control and view-only, list of connected people, desktop password,
  OpenID Connect, SAML, Kerberos, certificate and smart card sign-in, Cedar policies,
  text clipboard, audit log.
- Done: links for other people, with a name that the owner chooses. They can watch, or have
  control with `--control`. A password lets people watch too, unless the owner says otherwise.
  Everyone sees who is connected: in the browser a small list at the top edge, which is only
  there while someone else is, and in the native window's title. The owner changes access and
  removes people in that list or with `fae people`, while they are connected. It lasts when
  they come back. The native window gets its own list with the panel after this phase.
- Done: the desktop drops everything that people without control send, and logs the first try
  of each connection. Tested with a client that ignores the rules: it couldn't type, click,
  resize, make itself the owner, give itself control or remove someone.
- Done: each person's keyboard layout counts when they type, and only the owner's window
  decides the desktop's size while an owner is connected. Tested with a German and an
  American keyboard that took turns on the same key.
- Measured without a GPU, with scrolling text at 1920x1080: the owner gets 56 fps alone and
  58 with someone else on the poor link, who gets 44. Four people together get 51, and 44 with
  one of them on the poor link. All four ran on the desktop's own four CPUs, which were full,
  so the test with four has to be repeated with viewers on other computers.
- Done: the text clipboard in both directions, up to 1 MiB, for the owner. Without policies
  nobody else can use it. The desktop decides that, and tells them why. What someone copies at
  home is only fetched when an app in the desktop pastes it. Browsers can't be asked, so the
  page sends it when the person presses Ctrl+V, Ctrl+Shift+V or Shift+Insert. Tested with the
  native client on X11, with Chrome, and with a client that sends what it wasn't asked for.
  Not tested: Wayland, macOS, Windows, Firefox and Safari.
- Done: Cedar policies for joining, control, copying out and pasting in. The administrator's
  file replaces what Fae comes with, and the owner's can only forbid more. Changes reach
  connected people within seconds. A file that is wrong keeps the last good one, but stops a
  desktop from starting. A policy that fails denies. `fae policy` checks and tests them.
- Done: the audit log. It has who joined, left, was refused, removed or given other access,
  links and passwords that were made, what was denied and by which policy, and the size of
  copied text, never the text. The owner can change their own file, but not the managed
  service's.
- Done: the managed service, `fae service`. The part that the network can reach has an account
  of its own that can do nothing else. A second part runs as root and only talks to the first.
  It checks people through PAM, asks the policies, and starts their desktops with a session of
  their own. Pictures and keys never go through anything that runs as root.
- Done: signing in with the browser and with `fae connect fae://person@server`. PAM can ask more
  than a password, such as for a code. Coming back needs no password for 24 hours after the last
  use, for at most 7 days, and until the password changes or is locked. The browser forgets it with
  its tab.
- Done: OpenID Connect for the managed service, from the browser and from Fae's client, which opens
  the person's own browser. People get the account with their name, or the one that the
  administrator's rules give to them or their group. People who share an account each see only
  their own desktops, and policies, limits and the audit log know their own names. The library
  `openidconnect` checks what the provider says.
- Tested against Keycloak 26, over TLS too: signing in, cancelling, coming back, no account, no
  group that fits, a system account, two people in one account, a wrong secret, a provider that is
  down and one with an unknown certificate. An answer from the provider works once, and only in
  the browser that asked for it.
- Fae's own client comes back through the service's page, which asks whether both show the same
  number. So someone else's client can't get a person to sign it in, and providers only need one
  address.
- Not tested: Zitadel, Okta, Entra ID and Google.
- Done: certificates for the managed service, from the browser, a PEM file or a smart card. The part
  that the network can reach only checks that someone has the certificate's key. The part that
  signs people in checks who vouches for it, its dates and purpose, and lists of revoked ones.
  Accounts come from the same rules as with a provider. Pages of other sites can't use
  someone's certificate, because Fae only answers its own page.
- Tested: Chrome with a certificate of its own, and Fae's client with files and with software smart
  cards (SoftHSM), each with RSA, P-256 and P-384. Refused: a revoked and an expired one, one from an
  unknown authority, one for servers, one without an account, and a wrong PIN.
- Not tested: real smart cards, their readers, OpenSC, and Active Directory's certificates.
- Limits: someone who breaks into the part that the network can reach could sign in as people whose
  certificates they know, because only that part sees the proof. Lists of revoked certificates are
  files that the administrator keeps current; Fae doesn't fetch them or ask over OCSP. Browsers
  that sign in with a certificate use a WebSocket until they connect again.
- Done: Kerberos tickets for the managed service, from the browser and from Fae's client on Linux. The
  system's library is opened only if someone uses it. Active Directory and FreeIPA should both
  work, because they speak Kerberos.
- Tested with MIT Kerberos and two realms that trust each other: someone's own account, a person of
  the same name from the other realm, one without an account, no ticket, one used twice, and the
  computer's number in place of its name. The page was tested with tickets that curl got.
- Not tested: a browser that gets the ticket itself, because the one on the test machine can't load
  the Kerberos library. Also Active Directory and FreeIPA.
- Limits: people get no Kerberos ticket inside their desktop, which home folders on NFS can need.
  Tickets don't say which groups someone is in.
- Done: SAML for the managed service, from the browser and from Fae's client. Fae checks the
  signatures itself, with a small library that brings XML into its signed form. The other libraries
  need C code that would read what strangers send as root, or were rewritten days before. Fae reads
  only the exact text that was signed, takes few forms, and only takes the answer to a question
  from here, once. Tested with Keycloak, an answer that comes twice or late, and forged ones: changed,
  unsigned, signed by someone else, and with a second person hidden beside or inside the signed one.
  Not tested: other providers. Limits: no encrypted answers, no signed questions, and people can't
  start at the provider.
- Limits: someone removed at the provider can come back for up to 24 hours after signing in, unless
  the administrator uses `fae service sign-out`. With
  another port than 443, Fae's client needs a name in the address, such as
  `fae://me@server:8443`, and then only uses the provider if passwords are off.
- Done: limits on how many desktops run, as Cedar policies with a message for people. Two requests
  at once can't both get the last place.
- Done: an administrator's banner in Markdown. Browsers show it formatted and the native client
  as text. HTML in it is shown as text.
- Tested: both parts restarted while someone was connected, who came back by themselves, and the
  count of desktops stayed right. A desktop that ends says so, and none starts by itself instead.
  Another account can't reach the part that runs as root.
- Tested: an expired password, which people replace while they sign in, and a code from an
  authenticator app after the password, with `pam_oath` and the browser.
- Tested under systemd on Rocky Linux 8: `fae service setup`, signing in, a login session of its own
  for each desktop, a restart of the service with a desktop open, and `fae service remove`.
- Not tested: directories such as Active Directory, Duo, SELinux, and an administrator's
  own certificate for the service.
- Limits: owners run their desktops, so they can still get around policies with their own programs.
  Policies hold for guests and for what Fae itself does. Desktops from `fae start` don't count.
  Links and passwords that owners make aren't in the administrator's log, but who joins with them
  is. The browser's sign-in opens someone's only desktop without offering a second one.
- Done: `fae share NAME` makes a link for someone else, and `fae url` one for yourself.
- Limits: someone who tries to connect very often could push old lines out of the audit log,
  which keeps 100 MB. A removed person who knows the password can come back until it is
  changed. Several owners' windows still change the size in turn.
- Done: people who may only watch can ask for control, and the owner answers in the list of people.
  Everyone sees where the others point, and can draw over the desktop for them. Apps never get any
  of that. Policies can turn drawing off. In the browser there are buttons for all of it. Fae's
  own window shows pointers, drawings and who asks. Its buttons, and names next to the pointers,
  came with Phase 6.5.
- Tested: four people in one desktop, two in Chrome, one in Fae's window and one without a window.
  Drawings line up at different window sizes and after the desktop's size changes, go away when
  cleared, and nothing of them was typed or clicked in the desktop. Pointers and drawings go out
  together 30 times a second, so nobody can fill the connections of others with them.
- Done: in the browser, one small capsule at the top has the faces of who is there. It changes its
  shape for an answer to someone, the list of people, and drawing. Owners have their own picture:
  the OpenID Connect claim `picture`, or `~/.face` or the one from AccountsService. The desktop
  gets it as the owner, never as root, only over HTTPS, and makes it a square of 128 pixels
  without anything else that the file has. Guests have initials, because only the owner says who
  they are.
- Fixed: the others weren't told when someone joined who may only watch.
- Tested: the pictures from `~/.face` in Chrome, and getting one over HTTPS. Not tested: one from a
  real provider from start to end.
- The sign-in page has eight themes, each a large photo that fades into the plain dark color where the
  form is: a foxglove, a forest at sunrise, a coast, a forest in mist, a lake, a sunset, a
  shore and a mountain. The administrator picks one in
  `/etc/fae/page.toml`, and people can pick another in their browser. The page of a single
  desktop starts with the coast. Panels over a desktop look the same in all, and are solid.
- The typeface is Atkinson Hyperlegible Next, where a 1 can't be taken for an l. It is a part of the
  program. Letters it lacks, such as Cyrillic ones, come from the computer's own typefaces. Code in the chat has the
  monospaced typeface of the same family.
- The capsule with the others can be dragged along the top, or moved with the arrow keys. In its
  panel people choose between Float, Dock (a strip above the desktop, so that it covers nothing) and
  Hide. A thin line stays then, so that nobody is watched without a sign. Pointing at the line,
  someone who joins and a request for control bring it back. Tested in Chrome, with the mouse and
  the keyboard. Not tested: a touch screen.
- People draw with a pen, a highlighter, arrows, rectangles and ovals, in their own color. What a
  hand draws becomes a smooth curve. They can undo, also with Ctrl+Z. A spotlight makes everything
  dark but a circle, which follows the pointer or stays where they click. The wheel changes its
  size. There is one at most, and whoever asks last has it. Only pages have these buttons yet, and
  the native client shows what others do.
- People choose whether others see their pointer as a name, an arrow or a dot, from pictures of
  them in their own color. The native client shows dots only until it can write names.
- The owner's window decides how large the desktop is. If that is too large for someone else's
  window, the capsule asks the owner whether to resize it to fit everyone, down to 1024 by 640. A
  yes lasts until the owner changes their window's size or the others have left. Only pages ask yet.
- Following someone's view has no use yet, because everyone always sees the whole desktop. It
  comes when views can differ, such as with several monitors.
- Policies can block capturing the screen, with `captureScreen`. It is allowed unless they say
  something else. Still to test: the Windows client on a real computer.
- Done: device checks. `/etc/fae/devices.toml` names the authority that gives certificates only to
  managed computers, a claim from the sign-in provider, or both, and policies ask for it with
  `context.managedDevice`. The certificate is checked on each connection. A claim lasts as long as
  the sign-in, so a copied session would keep it until then. Tested in Chromium and with Fae's
  client: no certificate, and revoked, expired and unknown ones, are refused, and so is someone whose
  token from Keycloak lacks the claim. Not tested: a real device manager, and other providers.
- Done: an independent security review, by two AI models that hadn't worked on the code, one for the
  managed service and one for a single desktop and its clients. Neither found a way in for a stranger
  where everyone has a password, or a way for people who only watch to type or copy. What they found
  is fixed:
  - Someone with an account on the same computer could have finished a sign-in with a provider that
    another person started there.
  - Accounts without a password got in. Tokens outlived a change of the password.
  - A few strangers could keep everyone from signing in, or fill the service's folder.
  - Someone who only watches could freeze a desktop, throw its owner out, crash other people's
    clients with drawings, or make the video worse for everyone.
  - Someone who knew an old password could still use a login that they had started before it changed.
  - A changed server could read what someone copied in their other programs.
  - An owner could push what others did out of the administrator's audit log.
- Limits after the review: strangers with very many networks can still keep newcomers out while they
  try. Large companies behind one address can get ten wrong passwords at once, and then one each 30
  seconds. A desktop that someone else controls gets what is in the clipboard when a person goes to
  its window. The reviews didn't cover the GPU's code, macOS or Windows.
- The native client reads the computer's certificate from a file, or since Phase 8 from where device managers
  put it on macOS and Windows.
- Test: a modified client tries to type while view-only, claim to be the owner,
  skip the password and copy blocked data. All fail and are logged.
- Test: four people in one desktop, one on the poor link. The others see no
  slowdown.
- Test: a valid certificate signs in from a file and a smart card. Expired, revoked
  and unknown ones are refused.
- Test: Keycloak, Zitadel, Entra ID, Okta, Google and Active Directory sign-ins land in
  the right OS account. Removed users can't return.
- Test: limits on concurrent desktops, per machine and per person, including two
  requests at once for the last place and a limit lowered while desktops are open.
- Test: every policy action in both directions, live policy changes, invalid
  policies and rules that error (which must deny).
- Test: drawings line up at different window sizes, disappear when cleared, and
  never reach the apps underneath.
- Test: unmanaged, outdated and falsely reporting computers are refused. Checks
  rely on proof from a device manager or sign-in provider, not the client's
  word.
- Test: if a policy blocks screen capture, a capture on Windows doesn't show the desktop, and
  clients that can't do that, such as browsers, are refused. macOS is one of them: since version 15
  its way to capture ignores the setting for this. This only stops honest clients, and no camera.
- Done when: all pass in both clients, and an independent security review is
  complete.

### Phase 6.5: Settings, start window, chat and whiteboard

The native clients and the browser get their own screens:

- Build: one small panel, opened from the desktop's window, for settings and quality. It has
  the few choices that matter, such as less data, a limit for the connection, full screen and
  the keyboard, and a list of resolutions. Without a choice there, the desktop follows the window
  as it does now. The panel with the people stays small, so none of this goes there. Next to it
  is what is happening now: delay, frames per second, encoder, color mode and what limits
  quality. It follows each system's own style.
  Done in the browser and the native client, where egui draws it over the desktop, so that it
  works in full screen too. egui made `fae` 9 MB larger, 65 MB in all, and needs wgpu 30 instead
  of 31. The browser remembers the choices. The native client keeps them in
  its settings folder. Not tested: a real screen reader, and the native window on macOS, Windows
  and Wayland.
- Later: once Phase 7 brings settings for sound, printing and devices, one page gets
  too long. Then they get a list of sections on the left, like the settings of macOS.
- Build: a small gear opens it, in the panel with the people, to the right of the person's own
  name. That panel only shows while others are connected, so someone alone needs a way too.
  Done: someone alone sees a Settings button for a few seconds after connecting,
  and again when the mouse rests at the top edge. Ctrl+Alt+Comma opens it too, or Ctrl+Cmd+Comma
  on a Mac. The browser has nothing to choose about the keyboard, because only full screen
  changes which keys reach the desktop.
- Build: a start window, so that nobody needs a terminal. It lists recent desktops and takes
  an address. Command-line options stay.
  Done: `fae` alone opens it. It asks for passwords, shows the fingerprint of a new computer
  and the number for signing in with the browser, and lets people choose between several
  desktops. `ssh` asks its questions there too. If a session ends with an error, the window comes
  back and says why. Not there: certificates, smart cards and Kerberos, which still need
  `fae connect`. Something to click, such as an entry in the applications menu or an app for
  macOS, comes with the packages in Phase 12. Tested live on X11 with addresses on this computer,
  over SSH and with the managed service. Not tested: macOS, Windows, Wayland, a real screen
  reader, and signing in with the browser from this window.
- Build: chat for the people in a desktop, next to the list of who is there. Someone who joins
  later sees what was written before.
  Done, with a preview when someone writes and a count of what is unread. The policies call it
  `chat`. The desktop keeps the last 500 messages in memory, so they are gone when it ends.
- Build: the panel with the people in the native client, so that it does what the browser does.
  Done: the list, control, requests, one size that fits everyone, Float, Dock and Hide, and the
  chat with its agents. Ctrl+Alt+Period opens it, or Ctrl+Cmd+Period on a Mac. It draws only when
  something changes, so an open chat uses 0% of the CPU while nothing happens. The chat made `fae`
  4 MB larger, 69 MB in all. Not tested: a real
  screen reader, input methods in the chat, and the window on macOS, Windows and Wayland.
- Build: the rest of what people expect from a chat, chosen from what Mattermost and Slack have.
  It stays a chat for the people in one desktop, so that nobody needs another program next to it.
  It has formatting (bold, italic, code, lists, quotes and links), replies that quote a message,
  reactions, mentions, changing and deleting one's own messages, images that are pasted or
  dropped, and who is writing. The owner can delete any message. Other files come with file
  transfer in Phase 7. It doesn't get channels, direct messages, scheduled messages or a search
  over many desktops. Done in the browser and the native client.
- Build: the chat is at the right of the desktop, at its left, below it, or in a window of its own, in the browser and in
  the native client. Right is the default, and the desktop gets the rest of the window. In a narrow window, the chat is over
  the desktop. Done and tried on Linux, in Chromium and in the native client. Not tried: Safari, Firefox, macOS, Windows
  and Wayland. Some browsers only allow the window after the person has allowed pop-ups.
- Build: AI agents in the chat. An owner adds one, and it is in the list of people with a mark
  that says it is an agent. It gets a message when someone mentions it, with what was written
  before. People see that it works on something, its answer appears while it is written, and
  whoever asked can stop it. Before it does something that needs a yes, a card says what, and only
  the person who asked, or the owner, can answer. Fae isn't tied to one provider: an agent is any
  program that speaks the open Agent Client Protocol, as many do already, and it keeps its own keys.
  Policies call asking one `askAgent`. Agents as their own kind of principal, seeing the screen and
  using the desktop come in Phase 10.
  Done in the browser, the native client and with `fae agent`. Whoever asks also needs control of the desktop, because an
  agent works with the owner's account. When it asks for a yes is up to the agent, so the owner can
  choose its mode. Tested with a small program that speaks the protocol. Claude's own agent starts and
  opens a session, but hasn't answered yet, because that needs an account.
- Test: only those who may can ask an agent, and it stops at once. Text from the chat that tries
  to trick it can't answer its questions.
- Build: a whiteboard, an empty page to draw and write on together, on the drawing that is there
  already. It can be saved as a picture.
  Done in the browser and the native client, with a pen, a highlighter, arrows, shapes, text and
  an eraser. The same tools work over the desktop, in both. The policies call it `whiteboard`.
  Everyone who may use it can erase anything on it, but only the owner can clear all of it, with a
  second click. It stays in memory until the desktop ends. The native client also has everyone's
  name next to their pointer now, and lets people choose how their own looks.
  Measured in Fae's window: an open whiteboard uses 0% of the CPU while nothing happens. While
  someone draws, Fae takes 7% of a core. Without a GPU, the rendering takes one to two cores more.
  Tested live on X11 with one person in Fae's window and one in Chromium, in light and dark mode.
  Not tested: the dialog that asks where to save the picture in the native client, because the
  test computer has none, a screen reader, touch, and the window on macOS, Windows and Wayland.
- Test: everything in both works by keyboard and with a screen reader, in light and dark mode.
- Test: chat and the whiteboard have their own policies, and neither reaches the apps in the
  desktop. Text in the chat can't be HTML.

### Phase 7: Data and devices

- Build: full clipboard, files, audio, microphone, webcam, printing, touch,
  stylus, gamepad, USB, smart card, WebAuthn, other redirection.
- Test: each device with real hardware, per client, including unplugging it
  mid-use.
- Test: large and interrupted file transfers arrive intact and never slow input.
  Audio stays within 50 ms of video.
- Test: each feature is blocked when its policy says no.
- Done when: the client and feature matrix is filled in from real runs.
- Decided: folders from the person's own computer don't show up inside the desktop. Uploading and
  downloading is enough. A mount needs a package and permissions that many servers don't have, and
  apps would hang on slow connections.
- Done: copying files in both directions, in the browser and in the native client. A window shows the
  desktop's folders, and files that someone drops on the desktop go to its Downloads folder. Uploads
  and downloads have their own policies, `fileUpload` and `fileDownload`, about the path, type and
  size. By default only the owner may. They are about where a file really is, so links don't get
  around them, and are asked again every second while a file is on its way.
- A file is hidden until it is whole and on the disk, and only replaces another if someone chose that in the
  system's own dialog. After a lost
  connection, files start over by themselves. Whoever sends watches how long parts take, and keeps
  so little on the way that nothing else has to wait. Files also have their own queue, behind
  pictures and everything else.
- Measured with a browser over a WebSocket through a simulated link, how long the desktop took to
  answer while a large file was on its way:

  | Link | No file | Download, median and most | Upload, median and most |
  | --- | --- | --- | --- |
  | 1 Gbit/s, 4 ms | 6 ms | 6 and 30 ms | 6 and 35 ms |
  | 100 Mbit/s, 40 ms | 42 ms | 49 and 76 ms | 50 and 78 ms |
  | 20 Mbit/s, 40 ms | 42 ms | 48 and 86 ms | 59 and 83 ms |
  | 5 Mbit/s, 80 ms | 83 ms | 82 and 114 ms | not measured |

  The download used 88, 67 and 36% of the last three. With 5 Mbit/s and less, being quick costs
  half of the speed.
- Tested live: 41 and 60 MB in both directions and an empty file, compared by checksum, in Chromium
  and in the native client on X11. In Chromium also stopping a file, and a connection that broke with
  a file on its way in each direction.
- Not tested: dropping files on the native client, the file dialogs of GNOME and KDE (zenity's
  works), macOS and Windows, WebTransport and QUIC with a slow link, and Firefox and
  Safari. Dropping files on the native client can't work on Wayland yet, because winit has no
  support for it.
- Done: the desktop's sound, in the browser and in the native client. Fae itself is the PulseAudio
  server for its desktop, so it needs no root and no packages, and each desktop has its own sound.
  It mixes what apps play and sends it as Opus with 128 kbit/s, but only while someone listens and
  something can be heard. The policy `listen` says who may, by default everyone who may join.
- Opus comes from `rusty-opus`. Against libopus, on synthetic sound: the same delay, bitrate and
  closeness to the original, encoding in 6.2 instead of 7.4 ms for each second, and decoding in 3.1
  instead of 2.3 ms. Nobody has compared them by ear.
- Measured with a video that flashes and beeps at once, on one computer without a GPU: when the beep
  came, compared with the flash. Chrome alone, without a remote desktop, is 25 ms late.

  | Client | Average | Earliest and latest |
  | --- | --- | --- |
  | Fae, native client on Linux | 19 ms early | 35 and 13 ms early |
  | Fae, Chromium | 23 ms late | 0 and 52 ms late |
  | Selkies 2.3.1, Chromium | 102 ms late | 83 and 113 ms late |

  Three of 24 beeps in Chromium were 1 or 2 ms over the goal of 50 ms.
- CPU use of the threads for sound: nothing while the desktop is silent, 1.2% of a core with nobody
  listening, and 5% for the desktop and one native client together.
- Tested live: a 12 s tone without a gap in Chromium and in the native client, Chrome's Web Audio
  and PulseAudio's own tools in the desktop, volume and mute, a sound server that goes away and
  comes back on the person's side, and a policy that forbids listening while something plays.
- Not tested: how it sounds to people, real speakers and headphones, macOS and Windows (they only
  compile), Firefox and Safari, slow or lossy connections with sound, games and other apps that
  need little delay, and more than two channels from a real app.
- Done: the microphone, in the browser and in the native client. It is used only while an app in the
  desktop records, and only after the person has said yes to that app. A button at the top stays
  while it records. The policy `speak` says who may, by default only the owner. The audit log says
  who has used it, and with which app. Apps can also record what the desktop plays.
- Measured on one computer: the native client brings a beep to a recording app 46 ms after it came out
  of the microphone, between 42 and 50 ms.
- Tested live: a tone in PulseAudio's recorder and in Chrome in the desktop, turning the microphone
  off and on while recording, a tone that the desktop plays, and Chromium's own test microphone in the browser client.
- Not tested: a real microphone and voice, echoes, unplugging it, macOS and Windows, where the
  packages also have to say why they need it, Firefox and Safari, and the delay in browsers. The
  native client doesn't remove echoes until Phase 11.5. Browsers do that themselves.
- Done: rich text and images on the clipboard, in both directions, in the browser and in the native
  client. Policies tell them apart by `contentType`: "text", "richText" and "image". They go in parts
  behind everything else, up to 256 KiB at once. Copied files stay out of the clipboard, because
  uploading and downloading does that.
- Measured with Chrome in the desktop and Chromium as the client, with images full of noise that
  nothing can compress:

  | Link | Image | Copying out | Pasting in |
  | --- | --- | --- | --- |
  | Same computer | 16 MB | 1.2 s | 0.6 s |
  | 20 Mbit/s, 80 ms, 1% lost | 1.8 MB | not measured | 1.4 s |
  | 20 Mbit/s, 80 ms, 1% lost | 7.2 MB | 4.7 s | 4.1 s |

  Chrome in the desktop gives up after some seconds, so very large images on slow links may not
  paste.
- Tested live: every pixel is the same in both directions and both clients, text with and without its
  look, and pasting the same twice.
- Not tested: LibreOffice, Firefox and other apps in the desktop, Firefox and Safari as the client,
  and macOS and Windows.
- Done: printing on the person's own computer. Fae answers its desktop's apps like CUPS does, on a
  socket of its own, so it needs no root and no packages. There is one more printer, "Your-printer".
  The server's own printers stay in the list, because Fae passes on everything that isn't about its
  own. A document goes to whoever typed last, or else to the owner. The browser opens its dialog for
  printing, and the native client opens the PDF in the person's own program. The policy `print` says
  who may, by default only the owner, and the audit log has each document's name and size.
- Tested live: `lp` and `lpstat`, GTK's dialog and Chrome's in the desktop, without a CUPS on the
  server and `lp` also next to one with a printer of its own, in Chromium and in the native client on X11,
  and a document of 100 MB in Chromium.
- Not tested: paper from a real printer, macOS and Windows, Firefox and Safari, whose dialogs work
  differently, LibreOffice and Qt apps, and a CUPS on another server that wants a
  password. In the tests Chromium loaded the document for printing, but had no dialog to show.
- Limits: apps can only send PDF, which GTK and Chrome do. Two-sided printing, copies and the
  printer itself are chosen on the person's own computer. The native client leaves the PDF in the
  computer's temporary folder.
- Done: the camera, in the browser and in the native client. Programs in the desktop get "Your camera"
  from a library that Fae gives them through `LD_PRELOAD`, so it needs no root and no kernel module. It
  asks like the microphone does, and shares its button and its question. Until someone agrees, the
  picture is black. The policy `film` says who may, by default only the owner, and the audit log says
  who was seen by which app. The person's computer sends H.264 of at most 1280 x 720 with 2 Mbit/s,
  and less on slow connections. Encoding is `rusty_h264` in the native client and the browser's own in
  browsers.
- Measured on one computer: the native client brings a picture to a program in the desktop 25 ms
  after the camera had it, 95% within 30 ms. 17 to 20 ms of that are for encoding. All 30 pictures a
  second arrive. With 800 kbit/s for uploads, noise at 1280 x 720 starts at 2 Mbit/s, and
  settles at 0.2 Mbit/s and 14 pictures a second after 8 seconds.
- Tested live: ffmpeg and Chrome in the desktop, two sizes, turning the camera off and on, the
  microphone at the same time, WebTransport and a WebSocket, Chromium's test camera, and a camera made
  of Fae's own library for the native client.
- Not tested: a real camera, unplugging it, macOS and Windows, where the packages also have to say why
  they need it, Firefox and Safari as the client, phones held upright, and Zoom, Teams and Firefox
  in the desktop.
- Limits: 32-bit programs, Flatpak and programs that use PipeWire's cameras don't find it. A server
  where root installs `v4l2loopback` could do that later, as an option.
- Tested with a film, the first 30 seconds of Big Buck Bunny in 1080p60, on 4 CPUs without a GPU that
  also ran the client: 59.8 pictures a second at 1280 x 720, and 40 at 1920 x 1080, where the player
  itself only shows about 43 without Fae. In Chrome, its sound came 27 to 49 ms before the
  picture in the native client and 14 ms after it in the browser. Without Fae it is 8 ms after.
- Tested with a map in 3D from MapLibre with a video on it (`scripts/test-map.html`), in Chrome in
  the desktop: Fae shows all 22 pictures a second that Chrome draws without a GPU at 1280 x 720. At
  1920 x 1080 there are 11.
- Done: touch and pens. Programs in the desktop get up to 32 fingers of each person, and a pen with
  its pressure, tilt, rotation, buttons and eraser. X11 makes a mouse out of them for programs that
  only know that. They need the same permission as the mouse. The desktop only has a touch screen once
  someone touches it, because websites change with one. Fae's own panel comes out when a finger pulls
  it from the top edge, and drawing works with fingers.
- Tested live: two fingers, a pen and a mouse from Chromium's test tools, a program that lists what X11
  gives it, one that only knows a mouse, drawing on the whiteboard, and the native client inside
  another desktop, with its panel.
- Not tested: a real touch screen, a real pen, Safari on an iPad, Windows and GIMP or Krita.
- Left: the native client treats a pen as a mouse, or on Windows as a finger. winit, which makes its
  window, tells pens apart from version 0.31, which is a beta now. Until then, pressure needs the
  browser.
- Done: gamepads, in the browser and in the native client. The library that gives programs a camera
  also gives them gamepads, and is now the crate `fae-devices`. Each one that someone has looks like a
  wired Xbox 360 gamepad to games, comes and goes while they run, and vibrates. It needs the same
  permission as the keyboard. While the window doesn't have someone's attention, nothing on their
  gamepad counts. The native client reads them with `gilrs`,
  which would make `fae` need libudev, so `fae-udev` loads that only when it is there.
- Tested live: a program with SDL in the desktop, started before the gamepad came, all buttons,
  sticks and triggers, vibration, two gamepads, and unplugging one. The browser had made-up gamepads,
  and the native client ran in another desktop with Fae's own.
- Not tested: a real gamepad, a real game, Wine, macOS and Windows.
- Limits: 32-bit programs and Flatpak don't see them. Steam has 32-bit parts and wasn't tried. Where
  an administrator lets people use `/dev/uinput`, Fae could make real ones later, as an option.
- Done: programs also find the camera and gamepads through `libudev` and in `/sys`, as browsers, OBS
  Studio and Cheese do. `fae-devices` adds them to what the real `libudev` finds, and says when one
  comes or goes. It also offers the older kind of gamepad, `/dev/input/js0`, which Chrome reads. SDL
  now sees a new gamepad right away, and not after up to 3 seconds.
- Tested live: Chromium in the desktop with two gamepads, all buttons, vibration and unplugging one, a
  program with SDL, Cheese and OBS Studio with the camera, and a small program with the `libudev` of
  Ubuntu 24.04 and Rocky Linux 8. OBS Studio crashed before, whenever it used a camera, because
  `fae-devices` didn't find `libv4l2` for its plugins.
- Done: smart cards, in the native client. Programs look for `pcscd`, which needs root, at a socket
  whose place they take from `PCSCLITE_CSOCK_NAME`. Fae answers there, and the native client asks the
  PC/SC of the person's computer: a part of Windows and macOS, and pcsc-lite on Linux, which is
  loaded when it is there. It asks like the camera does, for each program, when that wants to use a
  card. The names of the readers, and what a card says about itself first, need no answer. The policy
  `identify` says who may, by default only the owner, and the audit log says which program asked. When
  the person turns it off or closes the window, the card is reset, so that it forgets the PIN.
- Tested live with a virtual reader and a made-up PIV card: a program in the desktop signs with
  OpenSC and the PIN, and the signature is right. That takes 1.3 seconds, as without Fae. Refusing,
  turning it off in the middle, taking the card out and putting it back, and pcsc-lite 1.9.5 from
  Rocky Linux 8, 2.0.3 from Ubuntu and 2.5.5. Red Hat's has room for more readers than the others and
  doesn't say so, so Fae looks at the library that the program has loaded.
- Not tested: a real reader or card, macOS and Windows, readers with a keypad, and browsers in the
  desktop.
- Limits: browsers don't let pages use smart cards. Readers on the server don't show up in the
  desktop, and programs in Flatpak don't see Fae's.
- Done: security keys, in the native client. `fae-devices` shows each as a `/dev/hidraw` device, which
  programs find through `libudev`. Fae speaks CTAPHID, the protocol between programs and keys, on the
  server, and sends only whole commands to the client. Chrome waits 3 seconds for a key to say hello,
  but as long as it takes for the person to touch it, so a slow link or a question from Fae doesn't
  break anything. The client talks to the real key with `async-hid`, which is written in Rust. It asks
  for each program, like with smart cards, and the same policy, `identify`, says who may.
- Tested live with a made-up key on the client's computer: Chromium in the desktop makes a passkey and
  signs in with it, and `ssh-keygen` makes a key, signs a file and checks the signature. Refusing, and
  cancelling in Chromium, both during Fae's question and while the key waits for a touch.
- Not tested: a real key, keys that only know the older protocol, plugging one in while connected,
  macOS, Windows, and Firefox in the desktop.
- Limits: Windows lets only administrators talk to security keys. Browsers don't let pages do it at
  all. 32-bit programs, and those in Flatpak or Snap, don't see the key.
- Done: serial ports, in the native client. Behind each is a terminal that the kernel makes for
  everyone, so data goes through it as fast as through any other. `fae-devices` shows it as
  `/dev/ttyUSB500` and on, and tells the desktop what terminals don't have: speeds, parity, breaks, and
  lines such as DTR, which restarts an Arduino. The client uses `serial2`, which is written in Rust.
  The person turns a port on in the settings, so nothing asks later, and the policy `connectDevice`
  says who may, by default only the owner.
- Done: the native client's settings have pages, General, Connection and Devices, with their names at
  the side, or at the top of small windows.
- Tested live with a made-up device on the client's computer: a program with pySerial finds the port,
  opens it with 115200 8E2, and gets an answer after 1.3 ms. 400 KB come back whole in 3.05 seconds,
  against 3.01 without Fae, because the made-up device takes that long. Breaks, another speed, `stty`,
  and unplugging it in the middle.
- Not tested: a real device, the lines that aren't data on real hardware, macOS and Windows.
- Limits: browsers as clients could do it with Web Serial, but don't yet. Programs that don't use the C
  library, 32-bit ones, and those in Flatpak or Snap don't see the port.
- Done: USB devices that programs talk to themselves, in the native client, without a kernel module
  and without root on the server. `fae-devices` shows each in `/sys/bus/usb/devices` and
  `/dev/bus/usb`, answers in place of the kernel's `usbfs`, and tells libudev about it, so everything
  that uses libusb works, and `adb`. Several programs can use one device, each with its own
  interfaces. What a program has is free when it ends. The client uses `nusb`, which is written in
  Rust. Transfers wait behind what people type and see, like files. The person turns a device on in the
  settings, and the policy is `connectDevice`, as for serial ports.
- What programs want from devices doesn't wait for the client's window any more. While that drew
  the settings, each answer took 8.1 ms. Now it takes 0.4.
- Tested live with a made-up device on the client's computer: `lsusb`, `dfu-util -l`, `adb devices`,
  and a program with pyusb: control, bulk and interrupt transfers, stalls, timeouts, settings and
  resets, two programs at once, one that is killed, and unplugging. 8 MB there and back come whole in
  0.1 seconds. An answer takes 0.4 ms in the median.
- Not tested: a real device, writing with `dfu-util`, a phone, macOS and Windows.
- Limits: no isochronous transfers, so no webcams and sound cards. Those have their own ways in Fae.
  Programs that ask the kernel without the C library, such as those with `nusb`, 32-bit ones, and those
  in Flatpak or Snap don't see the device. A device that comes back as another one has to be turned on
  again. Browsers as clients could do it with WebUSB, but don't yet.
- Done: 3D mice, in the native client. Programs on Linux get them from a service, `spacenavd`. Fae
  answers in its place on a socket of the desktop's own, in both versions of its protocol, and
  `fae-devices` leads programs there that only know the usual place. The client reads the mouse with
  `async-hid` on macOS and Windows, and asks the computer's own `spacenavd` on Linux. Like a gamepad, it
  needs control of the desktop, and it works while the window has the focus.
- Tested live with a made-up `spacenavd` on the client's computer: a program with the real `libspnav`
  gets all 121 movements in order, the buttons and which mouse it is, and one that only knows the
  usual place connects too. A model in OpenSCAD turns.
- Not tested: a real 3D mouse, Blender and FreeCAD, macOS and Windows.
- Limits: no browsers as clients. Programs that only know the maker's own driver, which speaks
  through X11, don't see the mouse. On macOS and Windows, buttons have the numbers that the mouse
  gives them, where `spacenavd` changes a few.
- Done: which features work in which client, in `docs/site/src/content/docs/reference/compatibility.md`. macOS, Windows and Safari haven't
  run at all. That is part of Phase 8, on real computers.
- Done: Firefox as a client. Before, it never got past "Connecting…", because it only gives decoded
  video as finished colors. The page makes the original values out of them again: brightness is off by at
  most 1 of 255 and color by at most 2, except for the most extreme colors. That takes 9 ms for each video in
  a picture of 1920 x 1080, measured in Node.
- Tested live in Firefox 153: typing, moving pictures, a tone without a gap, the microphone, the
  camera, text on the clipboard in both directions, and 40 MB down and 30 MB up, compared by checksum.
- Not tested in Firefox: how many pictures a second it shows, its delay, and what the table says.
- Tested on Rocky Linux 8: `scripts/test-rocky8.sh` passes with everything in this phase but Firefox's
  change, which is only in the page.

### Phase 8: All hosts and clients

- Build: pick up the desktop already open on a physical Linux machine, X11 or
  Wayland, including waking the machine over the network.
- Build: GNOME and KDE on Wayland, Windows and macOS hosts, phone and tablet
  clients, several monitors, single-app windows, moving between devices.
- Test: rerun the tests from Phases 3 to 7 on each new host and client.
- Test: move from the monitor to remote and back with apps open. The physical
  screen locks or blanks while remote, and local input can't take over.
- Test: add, remove, rotate and rescale monitors live, including in a shared
  desktop.
- Done when: each host passes everything its OS allows, with the limits written
  down.
- Built: `fae start :0` shares an X11 desktop that is open already. Fae joins it as a normal
  program, so it needs no rights that the person doesn't have. It takes pictures only of what
  changed and only while someone watches. `fae stop` stops sharing it, and its programs go on.
- Built: people type with their own keyboard's layout there, and the computer keeps its own. Keys
  that it doesn't have are lent for a moment, and given back at the end.
- Tested with Xvfb on the CPU: picture, cursor, typing from an American and a German keyboard,
  dead keys, AltGr, shortcuts, held keys, text copied both ways, other sizes, and the X server
  ending.
- Measured at 1920x1080 on the CPU, on the same machine as the viewer: nothing while nobody
  watches, 7% of a core while nothing moves, and 38% with a window of 900x700 that always moves.
  Taking a picture and passing it on takes 1.5 ms, 95% under 11 ms.
- Not offered there: printing, cameras, cards, security keys, serial ports, USB devices, gamepads
  and 3D mice. Programs that run already can't be told about them. Fingers and pens are the mouse.
  Viewers can't change the size.
- Not tested: a real monitor, a real graphics driver, NVENC, GNOME, KDE, touch, pens and several
  monitors.
- Built: the settings leave out the resolution there, in the browser and in the native client.
- Built: sound from there. Fae records what the speakers play from PulseAudio or PipeWire, only
  while someone listens, and follows when they switch to other speakers. Its parts come up to
  15 ms late once something plays, so 25 ms wait on the computer.
- Built: while the owner uses it from another computer, its monitor is dark, and its keyboard and
  mouse do nothing. Ten seconds after they leave, the screen is locked, and only then does the
  monitor come back. A small program of its own does this, so it also happens if Fae is killed.
  `--keep-monitor` turns it off. Guests alone don't make it dark: someone may sit there and be
  helped. Neither does a connection from the same computer.
- Tested: the monitor with Xorg's dummy driver, in all these cases. Keys from the display's own
  keyboard do nothing while the owner is away, and work before and after. The order of locking and
  light was checked with a stand-in for `loginctl`.
- Tested: two tones with a change of speakers between them, eight times. One short gap in 16 tones,
  as with Fae's own desktops in the same debug build.
- Limits: a browser that comes through `ssh -L` looks like this computer, so the monitor stays on.
  `fae tunnel` and `fae connect` say where they come from. If no program answers to logind's request, the screen isn't locked, and the log
  says so. A night light can show the picture for half a second. Microphones aren't offered.
- Not tested: a real monitor going dark, a real screen lock, and PipeWire.
- Built: waking a computer over the network. The desktop tells its owner's client the addresses of
  its network cards. From then on, the native client sends Wake-on-LAN's signal before it connects,
  which does nothing if the computer is awake. With a link or a password, it then tries again for
  a minute and says "Waking the computer". It doesn't wake a computer that goes to sleep during a
  session, because someone may have wanted that.
- Tested on a network of its own, with a computer that only answers some time after the right signal
  has come, for waits from 6 to 14 seconds. One without a desktop still fails after 5 seconds.
- Limits: browsers can't send the signal. The computer has to allow it, usually in its firmware, and
  most routers don't pass it on. Over SSH, the signal is sent but `ssh` isn't started again.
- Not tested: a computer that really sleeps.
- Built: `fae start :0` also shares Wayland desktops. The way in is the portal that desktops have in
  common for this, with the picture through PipeWire. The desktop asks at its monitor the first
  time and gives Fae a token, so that it doesn't ask again. GNOME also has a way for the person's
  own programs that never asks, and Fae uses that there, so that nobody has to be at the monitor.
- Built: the monitors' pictures are put together in one, and Fae follows when monitors are added,
  removed, turned or scaled. If someone there stops the sharing, it ends. If the screen is locked,
  the picture is black until it is unlocked.
- Fixed, also for X11: keys and buttons that were down when the sharing stopped stayed down for
  whoever sits there.
- Tested with GNOME 46 without a graphics card: two monitors, one turned, one scaled and one removed
  while someone watches, typing, shortcuts, clicks, scrolling, text copied both ways, sound,
  stopping it from GNOME, and the portal's question, answered with and without control, and with
  Ctrl+C. A stand-in for logind said that the screen was locked.
- Tested with KDE 5.27: the portal, typing, clicks and scrolling, but not the picture. KDE gives none
  without a graphics card. One step of a wheel scrolls two there.
- Measured with GNOME at 1920x1080 on the CPU, on the same machine as the viewer: nothing while
  nobody watches, 2% of a core while nothing moves, and 39% with a window of 900x700 that always
  moves, at 46 pictures a second. GNOME itself drew on the CPU too.
- Limits on Wayland: the monitor stays on, and the keyboard and mouse there keep working. A locked
  screen can't be seen or unlocked. GNOME and KDE leave out characters that the computer's own
  layout doesn't have. Desktops whose portal has no remote control, such as Sway's, can't be shared.
  Desktops without Xwayland can't either, because they have no display number.
- Known: GNOME 46 crashed once when its monitors changed during a test. It survived 48 changes with
  Fae and 48 without, so the cause isn't clear.
- Not tested: a real monitor or graphics card, KDE 6, a real lock screen, touch, a German keyboard on
  Wayland, and pictures that stay on the graphics card.

- Built: the page in the browser is the client for phones and tablets, without anything to install.
  A button next to the panel opens the device's keyboard. Above it are the keys that it doesn't have:
  Escape, Tab, Control, Alt, the arrows, and a right-click for the next tap. What someone
  writes stays above the keyboard. When a desktop is too large for the screen, two fingers zoom and
  move it. Otherwise all fingers are for the desktop.
- Tested in Chromium as an iPhone 14 and an iPad Mini, with a stand-in for the device's keyboard:
  typing, corrections, accents, Control and C, the arrows, zooming, moving, a right-click while zoomed,
  and opening and closing the keyboard.
- Not tested: real phones and tablets, their keyboards, Safari, and Android.
- Limit: a tap waits up to 70 ms for a second finger when the desktop is too large for the screen.

- Built: with **Use all monitors** on, the native client in full screen covers all monitors of the
  computer, and Fae's own desktop gets the same ones, in the same places. They may be added and
  removed at any time. The setting is off at first, and is there only if there are several monitors.
- Built: everybody in a shared desktop hears how its monitors lie, also in one from `fae start :0`.
- Built: Xwayland 23 and later know only one monitor. Fae gives it more in the way that headsets
  for virtual reality are announced, and tells X which part of the desktop each one is. Older ones,
  as in Rocky Linux 8, follow Fae's monitors by themselves.
- Fixed: GNOME stayed at 5120x2880 whatever size the window had, with Xwayland 23, and KDE did
  sometimes. Both took a new size for a new monitor and chose its largest one.
- Fixed: GNOME asked "The app Unknown wants to inhibit shortcuts" each time someone came back to
  Fae's window in full screen. It now asks once for each window, and Fae's has a name.
- Tested with two monitors of different sizes and Xwayland 23.2. In Fae's desktop: Xfce, Openbox,
  GNOME 46 and KDE 5.27. The native client ran in GNOME, as a program for Wayland and for X11:
  menus on the second monitor, a drawing across both, unplugging one and plugging it in again, and
  turning the setting off.
- Limits: GNOME, Cinnamon and KDE in Fae's own desktops show one wide desktop across all monitors, and so do
  programs that use Qt 5. They don't look at the parts that X tells. A way around it for later is to
  run GNOME and KDE on Wayland without Xwayland. The page in the browser shows all monitors in one window.
  NVENC can't encode H.264 wider than 4096, so the CPU does it then.
- Not tested: the client on several monitors on macOS and Windows, real monitors, and monitors with
  different scales next to each other, except in a unit test of how they are put together.
- Built: single apps. `fae run ssh://server gimp x.png` starts an app on another computer over SSH, and
  shows it in a window with its title, its icon and its size. Closing the window closes the app, which can
  still ask whether to save. `fae start --app -- gimp` does it without SSH, for `fae connect` and browsers.
- Built: such a desktop has no window manager of its own. Fae itself lets the app's main window fill the
  picture, puts dialogs in front of it with a small title bar, and passes on what the app wants: full
  screen, or more room for a large dialog. Nothing depends on GNOME or KDE.
- Built: the desktop ends when the app has. It has its own message bus until then, so programs that start
  others and leave, such as LibreOffice, work too. If a program is missing or ends without a window, Fae
  says so.
- Alt+Tab and the like stay with the person's computer here, also in full screen, and only one monitor
  is used, because the app is one of many windows there.
- Tested with xterm, LibreOffice, Chrome, Dolphin, Zenity and one with Qt: starting takes 1.2 to 1.8
  seconds. Over SSH in the native client in GNOME: writing, full screen and back, maximizing, a dialog larger
  than its app, closing from both sides, and a program that isn't there. In Chromium: the title and the icon.
- Limits: if an app has several main windows, they share one window here, with the newest in front. A window
  that grew for a dialog stays large. Titles of dialogs show only letters that the font Atkinson Hyperlegible
  has. Minimizing in the app does nothing. The app's icon isn't shown on Wayland and macOS. The managed
  service and the start window can't start single apps yet.
- Not tested: the client on macOS and Windows. Once, the first letter typed after GNOME itself had just
  started was lost. It didn't happen again in eight tries.
- Built: moving between devices. The desktop takes the size of the device where its owner presses, types
  or taps something. When that device leaves, another one of theirs gives it its size again.
- Built: **Another device** in the settings of the native client and the page shows a QR code and a link
  that open the desktop in the browser of a phone or another computer. They work once, for 10 minutes, and
  only the owner can make them. In the managed service, they lead to where people sign in.
- Tested in Chromium with a window and as an iPhone 14: both codes can be read, the link works once, and
  the size changes with each switch. A device that disappears without a word is noticed after 15 seconds,
  or at once if the other is used. The native client's code was read from a screenshot in GNOME.
- Not tested: a real phone, and the code in a running managed service.
- Limits: the code has the address where this device reached the desktop. If that was over SSH or on the
  same computer, it has the server's own name, which a phone may not find. Without a certificate that
  browsers know, the phone warns first, as with all links for browsers.
- Built: Windows hosts. `fae start` shares the open desktop, without an administrator and without a
  driver. The picture comes from Desktop Duplication, or from an older way that always works.
  Clipboard, files, people, chat, agents, policies and the audit log work as on Linux.
- Built: macOS hosts, in the same way, with ScreenCaptureKit. macOS asks the person once to allow it.
- Built: what these two have in common is one part of the code, and each system adds only what it has
  to: its picture, cursor, keys and mouse.
- Tested on Windows only in Wine 9: the picture in the native client and in Chromium, typing with
  an American keyboard, text that it doesn't have, held keys, menus, the cursor, text copied both ways, files on
  all drives, stopping and starting, and 66 of the unit tests. A key takes 60 to 115 ms to be seen in
  a debug build, at 10 to 20 pictures a second, because Wine only has the older way.
- Not tested: a German keyboard, except in a unit test, and images on the clipboard there. A real Windows
  computer, Desktop Duplication, sound, several monitors and connections
  over SSH there. The macOS host was first run in Phase 11.
- Fae needs macOS 14.2 or later, also as a client, because its sound library does. Hearing a Mac's desktop
  needs 14.6.
- Limits on both: only the open desktop, so no others beside it. The monitor stays on. The CPU encodes the
  video. Apps get no microphone, camera, card, key, USB device, gamepad or printer from people, because that
  takes a driver and an administrator. Keys work by their place on the keyboard with the native client, while
  browsers say what they type.
- Built: the native client signs in with certificates from the keychain of macOS and the store of
  Windows, also those that device managers put there, and with the Kerberos tickets of both systems. Keys stay
  where they are.
- Not tested: signing in with either. In Wine, only the options and their errors were tried, because it has
  no certificates and no tickets. The part for macOS only passed the compiler's checks.

### Phase 9: Running many desktops

- Build: gateway, session management API, web admin console, desktop pools,
  templates, containers and Kubernetes, per-user limits.
- Taken out again: chat rooms that stay when a desktop ends, and copying home folders between servers. Both were built and
  worked, but they are other products. Chat belongs to a desktop. Home folders of several servers belong on storage that
  the servers share.
- Design: a gateway is the same `fae service` as on every server, with a list of the servers in
  `/etc/fae/servers.toml`. It signs people in. For each server it signs a note that says who they are.
  The note works once, for a minute, and only at that server. Servers know the gateway's public key from
  `/etc/fae/gateways.toml`, and still ask PAM and their own policies. Only root has the
  gateway's key, so the part that the network can reach can't make up people. Servers don't need the
  gateway to keep their desktops running, and what desktops there are is always asked from the servers.
  Done, in the browser and the native client. Tested with a gateway and two servers in namespaces on one
  machine: desktops with the same number on both, one server that doesn't answer, and restarting the
  gateway and a server's service under a connected client. The GPU's part of the load is untested.
- Build: history in the admin console: how much desktops are used, connection quality, and CPU,
  GPU and encoder load, for each server and person. It stays on the organization's own
  servers. Fae sends nothing to anyone else.
- Design: the console at `/console` only uses the management API that other programs get too: JSON over
  HTTPS, with the token of the person's session or one for a program. The root part asks the policies
  (`observe` and `manage`, which nobody may do by default) and does it, or signs a note with the order for each
  server. Desktops tell the service every 10 seconds who is connected and how pictures arrive. The part that the
  network can reach asks all servers once a minute and writes a line for every 15 minutes into a file for each
  day, so there is no database that can be lost. Done. Tested in Chromium with a gateway and two servers in
  namespaces: messages in the browser and the native client, ending a desktop, resting a server, signing out,
  roles and tokens. The charts were looked at with made-up numbers for ten servers. The GPU's and the encoder's
  numbers are untested.
- Design: `/etc/fae/pools.toml` on the gateway lists the kinds of desktops: a name, the servers that can have
  them and what runs in them. The policies for `start` know the kind as `context.pool`, and people only see
  what they may start. The kind goes to the server inside the signed note. Machines go on and off with the
  administrator's own command, so Fae knows no cloud. Once a minute the gateway turns on a server if a kind has too few with
  room, and turns off those without desktops. It remembers which are off in a file. If all are off or full,
  the person waits, and gets their desktop when a server is there. Done. Tested in the browser, the
  native client and the console with two servers in namespaces, whose service a script stops and starts: servers
  that go off when idle, waiting for one, and one that is wanted while it goes off. Not tested with
  a real cloud.
- Design: a template is a container image, because then images, tags and registries already do what templates need:
  every server gets the same one, each desktop starts fresh from it, and an older tag brings the old one back. Podman
  runs it as the person, so nobody needs root. Fae's compositor stays outside, and the container gets the X11 socket, the
  desktop's own folder with its sound and devices, the person's home and the GPU. Done. Tested without a GPU:
  two versions of an image and back, nothing left over, sound, and an image that isn't there.
- Design: Kubernetes needs no code of its own. A pod is a server that the gateway turns on and off with `kubectl`, and
  all pods have one certificate. Pods have no accounts, so servers can make them, with user IDs that come from
  the names. Tested on one node with Kubernetes 1.34: two people get a pod each, and an idle one goes away. Homes
  are now on a volume that all pods share. Untested: that volume, several nodes and a GPU.
- Measured with `scripts/test-cluster.sh`: a gateway and ten servers in namespaces on one machine with four processors
  and 16 GB, without a GPU. 200 people who come half a second apart and type for 15 s all have a desktop after 119 s, and
  each waits 1.4 s besides typing. The gateway needs 54 MB for them. If a server is lost, its 30 people have another
  desktop after 20 s, and nobody else notices. After the gateway has started again, everyone has signed in again after
  60 s and has the same desktop. The whole test passes with 120 people. With 200, this machine runs out of memory
  when all services start again, because each desktop takes about 80 MB without a GPU. Fae has no database, so the test
  fills the gateway's disk instead. Processor and memory load are made up, and the GPU's and the encoder's are untested.
- Run again after all sign-in became one service, with 120 people: all have a desktop after 76 s, a lost server's 18 people
  have another one after 18 s, everyone is back 39 s after the gateway, and it needs 48 MB. All of it passes.
- The test found and fixed: people waited for one server even if it had too few places or never came, only eight people
  behind one address could type their password at a time, two desktops that started together could get the same
  number, and one gateway key in 64 didn't work in the command that Fae shows.
- Measured through the gateway, with everything on that machine: a key press takes 13.1 ms to the decoded picture, and
  12.5 ms without the gateway. 3D over a 1920x1080 screen has 46 to 48 frames per second, and 51 without it.
- Not tested in this phase: a GPU, real history over days, single sign-on through a gateway, several Kubernetes nodes,
  NFS and a real cloud. The console was tried with only the keyboard in Chromium.
- Test: 200 simulated users sign in within five minutes. Pools place them by
  CPU, memory, GPU and encoder load, and start and stop machines as set.
- Test: lose a server, the gateway and the database in turn. Desktops on healthy
  servers keep running.
- Test: a new desktop from a template matches it, holds no leftover keys or user
  data, and can be rolled back.
- Test: a profile follows its user across servers. Two servers open at once and
  a full disk don't corrupt it.
- Test: a container desktop uses the GPU without a
  privileged container.
- Test: everything in the admin console respects administrator roles, is logged,
  and works by keyboard.
- Done when: one administrator can run a ten-server test cluster from the
  console, with all failure tests passing.

### Phase 10: Recording, time travel and AI agents

- Build: recording; time travel (off by default) to scroll back and search
  on-screen text; watermarks; agents that see the screen and use the desktop, beyond the chat of
  Phase 6.5; extension SDK.
- Audit of the protocol, after recordings and before the rest of this phase, because it is harder to change
  once people use different versions. Each question gets numbers from the same links: none, 1% and 3%
  loss, 20 to 200 ms, and 5 to 50 Mbit/s. What wins is built, and what doesn't is written down with its numbers.
  - Streams: today video, sound, the pointer and everything else share one stream, so one lost packet
    holds up all of them. Compare that with a stream for each kind, a stream for each picture,
    and datagrams with error correction.
  - Slow clients: today the desktop takes a computer that decodes slowly for a slow connection, and
    makes the picture worse, which doesn't help. It should send fewer pictures instead.
  - Congestion control: BBR, CUBIC and what `quinn` offers besides, also with several people on one link.
  - Messages: Cap'n Proto against Protobuf, FlatBuffers and a format written by hand, in time, bytes and
    size of the page.
  - Alternatives as a whole: WebRTC and Media over QUIC, measured where there is something to
    run, and compared on paper with RDP, Citrix HDX, DCV and Selkies.
  - Time and memory for each step between a change on the screen and the picture, and between a key and the app.
- Results of the audit so far. "Simulated" means that `quinn` ran in virtual time with a model of the
  encoder. Links are written as round trip, loss and speed in Mbit/s. "Frozen" is the time in
  gaps of more than 100 ms between pictures.
  - Streams, simulated: a stream for each kind or each picture hardly helps with loss. Datagrams with
    parity do, so they are built.

    | Link | One stream | A stream per kind | Datagrams |
    | --- | --- | --- | --- |
    | 80 ms, 1%, 20 | 25.6% frozen, 36% of the sound late | 23.6%, 5% | 3.1%, 2% |
    | 200 ms, 1%, 50 | 56% frozen, 4.5 Mbit/s | 62%, 7.0 | 10%, 35.4 |
    | 200 ms, 3%, 5 | 75% frozen, 1.3 Mbit/s | 64%, 1.4 | 5%, 2.2 |

  - How it works: everything but pictures and sound stays in the ordered stream. Sound comes in datagrams,
    each with the packet before it. Pictures move to datagrams once the connection has lost
    something, with as much Reed-Solomon parity as the last losses ask for, and clients ask for what is
    still missing. All of it is in `fae-network/src/lanes`, at the edge of QUIC, so programs that
    connect over SSH, WebSocket or a local socket notice nothing.
  - Measured with `scripts/slow-link.py` and moving 3D at 1280x720, before and after. The longest gap is
    the one that 99% of the gaps don't exceed.

    | Link | Native client before | After | Browser before | After |
    | --- | --- | --- | --- | --- |
    | lan | 60 fps, 22 ms | 60 fps, 21 ms | 59 fps | 60 fps |
    | wan, 80 ms, 1%, 20 | 60 fps, 112 ms | 60 fps, 24 ms | not measured | 59 fps |
    | poor, 200 ms, 3%, 5 | 51 fps, 252 ms | 59 fps, 26 ms | 29 to 46 fps | 50 to 57 fps |

    On the poor link two to four times as much data gets through, so the picture is better too. In three
    runs of 18 to 25 seconds the browser was frozen for 1.9, 3.0 and 12% of the time, and before for
    4.1 to 5.8%. So a longer gap still happens now and then: the longest took a second.
  - Three people on one link with 200 ms, 3% and 5 Mbit/s freeze 60 to 70% of the time with every design. That is
    rare, and there is too little room for moving 3D. It can wait.
  - Losses in bursts, which are common on Wi-Fi and mobile links, froze pictures for 26% of the time in the audit. Parity now covers the
    last four pictures and not only one, so the next picture's parity helps too. The usual loss is an average, because the middle
    value was zero on links that rarely lose something, but then a lot. Simulated with the code of the server and the
    client, at 60 pictures per second, for 8 random seeds of 60 seconds each:

    | Link, always 4 lost in a row on average | Frozen before | After | Extra data before | After |
    | --- | --- | --- | --- | --- |
    | 20 ms, 3%, 40 Mbit/s of video | 0.3% | 0.0% | 11% | 17% |
    | 80 ms, 1%, 12 | 24% | 11% | 5% | 8% |
    | 80 ms, 3%, 12 | 35% | 4% | 17% | 21% |
    | 200 ms, 3%, 2.5 | 33% | 9% | 35% | 37% |
    | 200 ms, 3%, 40 | 70% | 15% | 11% | 17% |

    With 10 lost in a row it hardly helps: 13% before and 12% after. Single losses freeze nothing any more.
  - The same with a real desktop and `scripts/slow-link.py wireless`, which is 80 ms, 3% in bursts of 4, and 20 Mbit/s: 99% of the
    gaps in the native client were at most 118 ms before and 68 ms after, with 58 and 60 pictures per second. The browser was
    frozen for 3.6% and 1.9% of the time. On the poor link the browser went from 15.5% to none, and the native client
    stayed the same. One run of 20 seconds each, or three for the poor link in the native client, so small differences mean nothing.
    Not measured on a real wireless network.
  - Slow clients, simulated: with 20 ms to decode a picture, the rate fell from 40 to 5 Mbit/s for no
    reason. Clients now say how long a picture waited for the decoder. The desktop leaves that out of the
    rate and sends fewer pictures instead: 50 per second at the full 50 Mbit/s.
  - Congestion control, simulated: BBR, which desktops already used, did as well as none at all. With 80 ms, 1%
    and 20 Mbit/s, CUBIC and Reno fell from about 14 to 1.1 Mbit/s. The native client still used CUBIC for what it
    sends, and now has BBR as well.
  - A download on the same link, simulated: Fae fell to 1 Mbit/s next to it. It now keeps 6 to 7 of 50 Mbit/s,
    and 3 to 5 of 20.
  - WebRTC, measured: Chrome to Chrome with H.264, similar moving gears in 1280x720, and the same links. On wan
    55 fps, 1.8% frozen, and its buffer adds 88 ms. On poor 48 fps, 11.5% frozen, and 237 ms. Fae has no
    such buffer. WebRTC would also bring its own signaling and encryption, and servers to find each other.
  - Messages, measured with a picture of 10 KB: Cap'n Proto writes it in 308 ns and reads it in 274, Protobuf
    (`prost`) in 204 and 215, FlatBuffers (`planus`) in 644 and 8, and `postcard` in 252 and 14. A pointer's
    position has 48 bytes, 12, 48 and 9. Nothing here matters at some hundred messages per second, so
    Cap'n Proto stays. Its code is 164 of the 208 KB of the page's worker. The page now gets scripts and styles
    compressed, which leaves 49 KB.
  - Each step, on 4 cores with x264 at 1920x1080. The middle values while someone types: 1.6 ms to draw,
    1.0 to load the picture and 4.0 to encode it, and 11.5 from the key to the decoded picture. With 3D over the
    whole screen: 1.5, 4.1 and 9.0 ms. A desktop with one viewer at 1280x720 takes 170 MB of memory, and the
    viewer without a window 33 MB.
  - On paper: RDP adds parity to groups of packets over UDP and has a mode without repeats. Citrix HDX moves sound and
    graphics to a transport that accepts loss once delay and loss reach a limit, which is the closest to
    what Fae does. Amazon DCV uses QUIC if it can and otherwise WebSocket, and doesn't document how it treats
    loss. Selkies uses one WebSocket by default, and WebRTC if asked. Media over QUIC is still a draft
    (23, November 2026), is about sending to many, and leaves repairing losses to others. It wasn't measured.
  - Not measured: real networks, a really slow decoder, and time for each step on a GPU since these changes.
- Done: a chapter about the protocol for the developer guide, `docs/site/src/content/docs/development/protocol.md`, until the Starlight site of
  Phase 12 takes it. It says how connections, sign-in and lost packets work, and has the numbers of the audit with
  what wasn't tested. The end of that page has every message in both directions. It is made from
  the schema and its comments, and a test fails if it is out of date.
- Design of recordings: a recording holds the messages that clients get anyway: the video, sound,
  cursor, pointers and drawings, each with its time. So nothing is encoded a second time, and clients
  play it with what they have. It isn't a video file that other programs can open.
  - The recorder takes the pictures that people get. If nobody watches, it takes its own. It never
    holds anyone up, and a full disk ends the recording and not the desktop.
  - A recording is a folder with pieces. Each piece starts with a whole picture, at most every 10
    seconds and only if something moves. So a client can start anywhere, and a still desktop takes no
    space.
  - Each piece has its own key, made from the one before it. Whoever deletes old pieces keeps only
    a later key, and nobody can go back from that. The keys are in another folder than the
    recordings, `~/.local/state/fae/recording-keys`, so that recordings can be on shared storage. This
    can't help against backups of the keys, or against someone who gets into the account.
  - Time travel is a recording that forgets all but its last hours.
  - Two new policy actions: `record`, and `watchRecordings`, which also covers searching. Deleting takes
    both. Both are only for owners by default. Others who may watch only see recordings of the desktop as it runs now.
  - `/etc/fae/recordings.toml` can set the folder, how many days to keep recordings, and how many
    hours desktops may remember at most.
  - The files belong to the desktop's owner, who can also delete them. So this is no proof
    for auditors. The audit log says who recorded, watched and deleted what.
- Going back in time is more than searching for text:
  - Each moment has a tag with the app that had the focus and its window's title. Fae knows both from its
    own compositor and from X11, whatever desktop runs in it. Text typed isn't recorded.
  - An interactive timeline shows the apps as stretches in color, with the moments that a search found.
    The apps' icons are above them. People can move over it to see small pictures, the app and the time,
    zoom, and show only some apps.
  - Dragging over it selects a period. People can ask an agent of their choice what happened in it.
  - Text comes from the apps themselves where they give it to screen readers (AT-SPI on Linux), which is
    exact and cheap. For all others there is OCR on the desktop's own computer, at low priority, and only
    where the picture has changed. Compare Rust crates such as `ocrs` for errors, load and size.
  - AI can say what someone was doing, such as "reviewing a pull request", from the tags, the text and some
    pictures. It is off by default, and people choose the model. It can run on their own server.
  - Search covers what was seen, said and heard, and can be limited to an app, a window or a browser's tab.
    Replaying shows captions if there is a transcript.
  - Tags, text and activities are encrypted with the recording's keys, and go away with it.
  - Look at how screenpipe does this: what it reads and when, and what it costs. Only for ideas: its
    license doesn't fit Fae's, so none of its code or crates are used.
- Going back in time, done in the page and in the native client: the app in front and its window's title, the text on the screen,
  search in one recording or in all, and the timeline.
  - `fae-reading` reads text with the two small networks of PP-OCRv6 (Apache-2.0, 6 MB) and the Rust crate `rten`. On
    a test page with 87 lines it got 0.25% of the characters wrong, and found 99.7% of the words. On one core, a full page
    of 1920x1080 takes 3.5 s, about 28 ms for each line. The next larger networks have 31 MB, are four times slower and found all words.
  - Only what is new and still for two seconds is read, in a thread that stands back for everything else
    and rests three times as long as it works. On Windows and Linux that thread has the lowest priority. On a Mac it hasn't.
  - Measured at 1920x1080 on 4 cores, with a full page of new text every 8 seconds: 12.1 ms from a key to the picture without
    a recording, and 12.4 ms with it. Reading took 23% of one core, all of it at the lowest priority. The desktop
    needed 144 MB more memory, and most of that stays until it ends. A minute had 40 KB of notes and 4.5 MB of video.
  - A search over 8 hours with 60 lines on the screen takes 0.3 s, and the timeline of it 0.08 s.
  - Each piece of a recording has a second file with its own key for this. So it goes away with the piece.
  - On Windows and on a Mac there are no icons yet, a Mac doesn't tell the titles of windows, and a desktop with Wayland that was open
    already doesn't tell which app is in front.
  - People can choose a part of the timeline and ask an agent of the chat about it. Each person has a
    conversation of their own for that, because the agents in the chat tell everyone what they know. The agent only gets text,
    at most 120,000 letters, and longer parts lose lines everywhere. It starts in its usual mode and not in the one
    that the owner has chosen, and whatever it wants to do is refused. So a hostile text on the screen can only change what it says,
    unless its own settings let it act without asking. Tested with a stand-in and not with a real model.
  - "Activities" are such a question too: "List what was done, and when". So nothing is sent anywhere
    until someone asks, instead of labels that are made all the time.
  - Decided against taking text from the apps themselves (AT-SPI). Each toolkit has to have it turned on inside
    the desktop, Chrome only with an option, and Fae would change how other people's apps run. Reading the picture works for all of them.
  - The last five searches that led somewhere are offered again. They are only in memory.
  - The timeline shows how much people did. Each app's bar is pale, and a solid shape in it rises with the
    share of seconds in which someone used the keyboard, a mouse, a finger, a pen or a gamepad. It isn't how much
    the screen changed, because a video that plays is no work. Only these seconds are counted, about every five of
    them, and never what was typed. Older recordings don't have it.
  - Each app has a tag for what it is for, such as development, web or email. It is in the timeline and filters
    the search. On Linux it is the category in the app's own desktop file, so Fae keeps no list of
    apps. An app without one has no tag. There are no tags on Windows and on a Mac yet. Checked in Chromium
    and in the native client on Linux.
  - A browser is for everything, so its pages get a tag of their own, such as email, development, news or
    travel. It is the kind of page and not its topic: an encyclopedia is reference, also with an article about a film.
    `fae-reading` compares the words of the title and the page with a short description of each kind, with a
    table of word meanings (potion-base-8M, MIT, cut to 3.8 MB). It loads in 7 ms and takes less than 0.1 ms for a page.
    If two kinds are almost as near, the page just stays "Web".
  - Of 96 tags that it gave in tests, 87 were right. 54 of 142 pages that have a kind got none. By group: of 97 web apps,
    described by hand from memory, 69 were right, none was wrong and 28 had no tag. All 12 pages of real sites for developers
    were right. Of 149 screenshots of ordinary sites, 6 were right, 8 wrong and the rest had no tag.
    The limit was chosen with the same pages, so real use can be worse. The table is English, so other languages get fewer tags.
    Models that look at whole sentences (MiniLM, 23 MB) and models with training on some of these pages weren't better.
  - Not evaluated yet: a small local model that says in a few words what was done. It has to be optional and must
    not slow the desktop down.
- Recording is done, in the page and in the native client. What people say into the microphone of an app is
  in it, mixed with the desktop's sound.
  - Measured on 4 cores with x264 at 1920x1080. Typing: 11.7 ms from a key to the picture without
    recording, 12.1 ms with it, and 11.5 ms with time travel as well, so no difference that
    can be measured. Moving 3D: 53 frames per second without and 54 with it, for the same CPU time.
  - A desktop where someone types took 5 kB per second in one run, and moving 3D 1.1 MB per second, which is
    18 MB and 3.9 GB in an hour. A still desktop takes nothing.
  - A jump took 45 to 70 ms on the same computer.
  - Not done: files that have expired are only deleted when their owner starts a desktop or opens the
    list. The chat and the whiteboard aren't recorded.
- Watermarks are done: the person's name, the computer and the date, faint and all over the picture. A policy decides
  who has one, with the action `skipWatermark`. Nobody has one by default.
  - The desktop draws it into the video. A changed client or a browser's tools can't remove it, and every client shows it.
    A new policy applies at once, also to people who are connected.
  - Each person with a watermark gets a video of their own, except that the main video has one if all people in the
    desktop have the same. So whoever is alone keeps the GPU's encoder. The others' videos are encoded on the CPU.
    While the whole screen scrolls, each of those needs about 85% of one core. With three of them and all the clients on
    the same 4 cores, everyone got 32 to 41 pictures per second instead of 49.
  - Recordings have none, so people with a watermark can't watch recordings.
  - Measured on 4 cores at 1920x1080 while text scrolls by, a line at a time: drawing it takes 0.35 ms for a picture, and 1.5 ms in 4K.
    The video needs 2.3 times the data, 3.5 instead of 1.5 Mbit/s, because the mark stays where it is while the text moves
    under it. Typing costs nothing more, as only what changes is sent.
  - Text is laid out with `cosmic-text`, which is Rust, for names in every script. It adds about 2.4 MB. If the
    computer has no font for a name, boxes stand for its letters.
  - It says who made a photo, but doesn't stop anyone from making one, and someone with patience can paint it over.
    It works with NVENC. Not tested: on Windows and on a Mac.
- A second watermark that nobody sees is done, off by default. A policy turns it on with the action `skipHiddenWatermark`, and
  `fae watermark` says whose picture it was.
  - It makes half of the pixels darker by one step of 255, in blots of about five pixels. The pattern repeats every 512
    pixels and comes from a random number that each connection gets. The audit log says whose number it was, so there is no
    key to keep. Whoever looks for it only has to compare the picture with the patterns in the log.
  - Research supports this: patterns of slightly brighter and darker areas over the whole screen weren't noticed in a study, and
    cameras still see them (Gugelmann and others, 2018; Piec and Rauber, 2014). Newer work (ScreenMark, 2024) trains a neural network
    for it, and isn't needed here because the log already says who can be in question. Only summaries of these papers were read.
  - Tested with a page of light text, one of dark text, a web page and a photograph, through the real desktop and a browser.
    Each was found again in a screenshot, a part of it, a JPEG of quality 75, a copy of 70% of the size, and two simulated photos,
    from the front and from the side: 24 of 24. A mostly empty screen failed at 70% of the size with a JPEG of quality 70.
    None of 56 pictures without a mark, or with one that isn't in the log, was given to anybody.
  - The photos are simulated, with the screen's subpixels, blur, moiré, perspective, noise and JPEG. No real photo was tested,
    and no real person was asked whether they see it. On these screenshots nothing can be seen.
  - Measured on 4 cores at 1920x1080 while text scrolls by: drawing takes 1.8 ms longer, 56.5 instead of 59 pictures per second,
    27% more CPU time, and no more data. A still page needs about 10% more data, once. Looking for it takes one or two seconds
    for each picture.
  - Someone with the visible one doesn't get this one. An owner who runs their own desktop can read and change their own log.
- Agents that see and use the desktop are done. An agent only gets this if its owner chose it, with
  `fae agent add --desktop see` or `use`.
  - It works with every agent that speaks the Agent Client Protocol and takes tools over the Model Context Protocol.
    Fae gives it tools to look, wait, click, move, drag, scroll, type and press keys. After each one it gets a new
    picture, once the desktop has been still for a moment.
  - Agents are their own kind of principal in the policies, `Fae::Agent`. `join` lets one see and `control` lets one use.
  - The tools only work while the agent answers someone who may ask it. Fae itself asks for a yes before the first
    click or key of each answer, whatever the agent's own settings are.
  - Its pointer has its name. Every look, click and key press is in the audit log, but not what it typed.
  - Measured on 4 cores at 1280x800: a look takes about 0.2 seconds, and an action with its picture 0.75 seconds. Half a second
    of that is the wait for the desktop to be still.
  - Tested in a browser with a small program that stands in for an agent: it clicked and typed, was refused after
    a no, did nothing more after a stop, and couldn't do what a policy forbids. Not tested: an agent with a
    real model, and Windows, Mac and GPU desktops.
  - An agent runs with its owner's account. If its settings let it run commands without a question, it can
    reach the desktop in other ways than these tools. Another account or a container would prevent that. The
    README says so.
- The extension SDK is done, and there is no library to learn. `fae channel NAME` in the desktop and a command on
  the person's own computer are connected through their standard input and output, so every language works.
  - The person names the channel and its command with `fae connect --channel NAME=COMMAND`. Only the name goes to the
    desktop, which can't choose what runs. The policy `useChannel` says who may, by default only the owner, and
    the audit log says when one was opened.
  - Data on channels waits behind pictures and everything else, and its sender keeps little on the way, as with files.
  - Measured with the release build on one computer: 300 MB there and back in 1.9 seconds, and a short question with
    its answer in 0.35 ms.
  - This showed that files and channels took each lost packet for a full connection, and slowed down far too much.
    Now they only do that when everything was late for two rounds in a row. On simulated links, with
    how long a key takes to change the picture, at the median, over the whole run:

    | Link | Before | Now | Keys before | Keys now |
    | --- | --- | --- | --- | --- |
    | 20 Mbit/s, 80 ms, 1% loss | 1.7 up, 1.5 down | 12.9 up, 13.5 down | 90 ms | 91 to 94 ms |
    | 5 Mbit/s, 200 ms, 3% loss | 0.5 up, 0.5 down | 0.4 up, 1.1 down | 212 ms | 212 ms |

    The slowest key on the first link took 266 ms instead of 151 ms. The second link is still far from full.
  - Tested live on Linux with the native client: answers after the end of the question, commands that don't exist, programs
    that are killed, a policy that changes while a channel is open, and a client that leaves. Not
    tested: Windows, where only the shell ends and not what it has started, a Mac, and files themselves
    over the two links above. Browsers have no channels.
- The privacy and security review of this phase is done, and no serious finding is open. The code for recordings, their keys, search,
  agents, channels and lost packets was read as an attacker would read it: a guest, a changed client, a changed
  desktop, a hostile page on the screen, and someone who gets the recordings' files. It was a review by the
  same author, not by an independent one.
  - Found and fixed:
    - A late click could answer an agent's next question. If the owner and whoever asked both said yes to one, or one of
      them clicked twice, the second yes counted for the next question, which nobody had read. Each question's
      choices now have its number.
    - A client could ask for the same lost packets again and again in one question, and each time the
      desktop put them together. Now each counts once, and only as many as there is room for.
    - Whoever had a channel could send without waiting, and fill the memory of the other side. Now that ends the channel. A desktop could
      also start any number of programs through a channel, and now at most 32 at once.
    - If a policy lets others have channels, one of them could offer the owner's channel under the same name and get what the
      owner's programs say. Now the owner comes first.
    - If a connection moved to another network, its count of lost packets could start again and be
      smaller than before. That is now taken as a new start.
  - Looked at and fine: keys of deleted pieces can't be made again, names of recordings can't lead to other files,
    each piece, search and question asks the policy again, the page puts no text from others into its HTML, only web addresses
    become links, and what an agent does is checked against the policy each time.
  - Stays as it is, and the README says so where people decide: an agent runs with its owner's account. Recordings and
    their text have all that the screen shows, also passwords that an app shows. Text for an agent goes to whoever runs its model.
    The owner can delete their own recordings and log. Expired recordings are deleted only when their
    owner starts a desktop or opens the list.
  - A changed desktop can make a client use up to a few hundred MB of memory with made-up packets. It can only slow
    down the person who chose to connect to it.
- Still open after this phase, because nothing depends on it: a small local model that says what was done, icons and tags of
  apps on Windows and on a Mac, and letting people with a watermark watch recordings with their mark over them. Any
  agent for the chat can be asked what was done, also one with a local model, but that wasn't tried.
- Test: nothing is recorded until it is turned on, and everyone connected sees
  that it is on. Policy decides who can record, watch and search.
- Test: recordings are encrypted, expire on time, and deleted ones can't be
  recovered or found by search.
- Test: search finds known text at the right moment, and recording adds no more
  than 5 ms of delay.
- Test: an agent can do only what its Cedar policy allows, shows in the
  connected list, is fully logged, and stops at once when the owner says so.
- Test: hostile text on screen tries to trick the agent. Policy still blocks
  what it isn't allowed to do.
- Done when: all pass, and a privacy and security review has no serious open
  findings.

### Phase 11: AMD and Intel GPUs, and more formats

- Build: whatever `fae probe`, the desktop, the encoders, Chrome, containers and pools
  need on AMD and Intel.
- Build: AV1 and H.265, on the GPU where it can and otherwise on the CPU, for clients that can
  decode them. AV1's tools for screen content suit text and flat color, and both help on slow
  connections.
- Build: JPEG XS for wired local networks, in the native client, because browsers can't decode it.
  It needs far more bandwidth, for less delay.
- Build: more effort in the encoder for people with a slow connection, if that is measurably
  better. Until then only the bitrate follows the connection.
- Measure first, because they are written in Rust: `rusty_h265`, which only decodes, `rusty_av1e` and
  `rusty_av1d` for AV1, or `rusty-av1-toolkit`, and `oxideav-jpegxs` for JPEG XS.
- Measure: the encoder of `rusty_h264` against x264 again. Without x264, all of `fae` could be
  Apache-2.0. In version 1.0, on 1080p with scrolling text, it takes 22 ms for a picture instead of
  6 on one core, and up to 0.5 s for some. The pictures are 3.8 times as large, for 1.3 dB more. It also
  can't sharpen only a part of a picture.
- Measure: Vulkan Video, one interface to encode on GPUs of all three makers, and to decode in the
  native client, which uses the CPU today. It needs recent drivers, so Rocky Linux 8 may lack them.
- Results of the formats so far, on 4 cores without a GPU. Four recordings of 3 seconds at 1920x1080 and 60 pictures per second:
  typing, scrolling text, scrolling a web page, and turning gears. H.264 is x264 with nearly Fae's settings. The others have
  their settings for the least delay. The table has the data at about the same error, in Mbit/s.

  | Recording | Error | H.264 | AV1 with libaom | AV1 with SVT-AV1 |
  | --- | --- | --- | --- | --- |
  | Typing | 54 dB | 0.54 | 0.28 | 0.24 |
  | Web page | 57 to 59 dB | 0.25 | 0.13 | 0.10 |
  | Scrolling text | 46 to 47 dB | 5.0 | 1.5 | 2.5 |
  | Gears | 47 to 49 dB | 5.1 | 2.9 to 4.2 | 4.2 to 6.8 |

  - Time for a picture: H.264 takes 3 to 4 ms, libaom 9 to 17 ms and SVT-AV1 6 to 24 ms, with five to six times the CPU
    time for libaom. So AV1 can only help where the connection is the limit and not the CPU, or on a GPU.
  - libaom writes full color (4:4:4) with the same data for text, and up to a quarter more for the gears. SVT-AV1 can't.
  - Encoding AV1 in Rust is too slow: `rav1e` at its fastest took 32 to 75 ms, and needed as much data as H.264.
    `rusty_av1e` writes the same bytes and says that it is 10 to 18% faster, so it wasn't built.
  - Decoding AV1 in Rust is fast. `rusty_av1d` takes 1 to 3 ms with four threads and 1.4 to 7 ms with one.
  - H.265 on the CPU (x265) needs more data than H.264 for all three recordings with text, and takes twice as long or more. The gears
    weren't finished. It stays only as a question for GPUs.
  - JPEG XS is left out. `oxideav-jpegxs` takes about 100 ms to encode a picture and as long to decode it, on one core. A picture is 450
    to 580 KB without loss, which is more than 200 Mbit/s.
- Done: AV1 with libaom for people with a slow connection (`fae-aom`). libaom is C, but nothing in Rust comes near.
  - Someone gets it if their client can decode it and their connection carries less than 10 Mbit/s, if they allow less than that, or if they
    use less data. That is decided when they or someone else connects. Everyone else keeps H.264, and so do recordings.
  - It has the full color in one video, sharpens still parts like H.264, and ends with the original pixels.
  - The server needs four processors for it. If a picture takes more than 50 ms on average, nobody else gets it for five minutes.
  - The native client decodes it with `rusty_av1d`, browsers with WebCodecs if they can do 4:4:4.
  - Fae also finds out sooner that a connection is slow, from the first two large pictures. A connection isn't taken for a better one
    anymore while next to nothing is sent.
  - Switching between full windows at 1920x1080 over 80 ms and 2 Mbit/s: 0.3 to 0.6 s after the key, the picture is within 41 dB of the
    final one or better. With H.264, the hardest switch had 25 dB after 1.2 s, where text can't be read. Over 200 ms, 3% and 5 Mbit/s, AV1
    takes 0.3 to 0.6 s and H.264 up to 1.2 s. The first switch of a connection is still H.264.
  - The recording of scrolling text with a limit of 1 Mbit/s: 38 dB with AV1 and 18 dB with H.264.
  - Text that scrolls in a terminal over 2 Mbit/s: 2 KB for each picture instead of 4, as many pictures, and shorter gaps.
  - Moving 3D over 2 Mbit/s: 28 pictures per second instead of 21. The viewer ran on the same four processors.
  - The price is CPU time: 1.4 to 1.6 processors while the whole screen moves, instead of 0.4. Nothing while it is still.
  - Not tested: real slow networks, Firefox and Safari, Windows and macOS, and many people with AV1 on one server.
- Written, but never run on AMD or Intel: H.264 on their GPUs (`fae-va`).
  - One small interface opens the GPU, holds pictures and encodes them. Behind it are Vulkan Video and VA-API, and nothing else in
    Fae knows which one is used. Vulkan comes first. If it can't start, VA-API is tried, and then the CPU.
  - Vulkan needs a map that says which rows get better. AMD's driver in Mesa has had it since version 26, for GPUs since the RX 5000 series
    and Ryzen processors of that time. Intel's driver for Linux has no such map, and hides encoding behind a debug switch in Mesa
    26.2, so Intel gets VA-API.
  - The Vulkan side was run against a driver that does nothing, with the checks of Khronos on: 900 pictures in three sizes, without a
    mistake against the specification. On December 25, NVIDIA's T4 encoded with it too, also without a complaint. Whether the
    pictures are right is still unknown.
  - With VA-API, the desktop is drawn into the encoder's own memory, so no picture is copied. With Vulkan, the GPU copies it once. The
    CPU only reads the pixels it needs.
  - The GPU gets a fixed quality for each picture. Fae chooses it from the size of the last ones, and encodes a picture
    again if it became too large, at most three times. That works the same with every driver.
  - Without a GPU, only these were tested: that choice, the headers of the video with FFmpeg, and the drawing with Mesa on the CPU.
  - Red Hat, Rocky and Fedora leave H.264 out of Mesa, so AMD GPUs there need another driver package. Until then the CPU encodes.
  - The console shows the load of AMD GPUs. Intel's drivers have no simple way to ask.
- Measured: NVIDIA keeps NVENC. For scrolling text, Vulkan's H.264 needs twice the data of NVENC's. H.265 is 1.8 to 2.6 dB better than
  H.264 at about the same data or less, with NVENC ([results](results/streaming-t4.md)).
- Measured: decoding H.264 on the GPU with `gpu-video`, which is mostly Rust, takes 5.5 ms for a 4K picture instead of 14 on the CPU, and next
  to no CPU time. It also uses VideoToolbox on a Mac.
- Done in the native client and in browsers: sharp text on screens with two pixels for one, such as Retina. The desktop has half of their pixels
  otherwise and is stretched, so all its text is soft. The first person who used a Mac for this saw it at once. A switch
  gives the desktop all of the window's pixels.
  - Everything is small then, until the desktop's own scaling makes it larger. With XFCE 4.18, that works at once while it runs.
  - Fae can't do that part. The density that X servers tell programs only reaches those that start later. If it is there from the
    start, XFCE enlarges its text but not its panel, and KDE 5.27 removes it. GNOME wasn't measured.
  - The pointer gets as many pixels as the desktop's scaling gives it, and stays as large as others on the screen. On a Mac, that
    wasn't tested. Chromium was, with a simulated screen. Firefox and Safari weren't.
  - Left out for a desktop on several monitors. With all their pixels, it would be too large for NVENC, which stops at 4096 a side.
    A single screen that is wider, such as 5K, loses NVENC too, and the CPU encodes.
- Done: the native client's start window has the same eight themes as the page for signing in, and the list of recent desktops has
  a small picture of each. The client takes it when someone leaves the desktop, and keeps it on their own computer, for them
  only. Where the administrator blocks capturing, there is none. It goes when the desktop leaves the list.
- Done: the connection's settings show how much of the delay is the network, as QUIC measures it. Over SSH, HTTPS and gateways it isn't
  known. Browsers don't show it yet.
- Done: menus at the top of a Mac's screen, with each page of the settings, full screen, and the frame rate and delay. Those can stay
  in a corner of the desktop, on every system. The first person with a Mac has used the last one. The others passed the compiler's checks only.
- Done: the native client puts the two videos together on the GPU, which decoding there needs.
- Built, not tested on a GPU: decoding there in the native client, with `gpu-video`. Pictures stay on the GPU until they are on the
  screen. The CPU starts, and hands over at the next whole picture once there is a window. It takes over for good if the GPU fails.
  - A test compares the GPU's pictures with the CPU's, on Linux, macOS and Windows. It does nothing without a GPU that can decode.
    Drawing such pictures was tested with Mesa on the CPU.
  - `gpu-video` uses a small C++ library for memory. The C++ library it needs is linked into `fae`, so computers don't need it.
- Done: the native client's start window looks like the page for signing in. Seen on Linux only.
- Done: the owner's own computers can come back for as long as the desktop exists, and a desktop that leaves the client's list
  takes its key in the keychain with it.
- Fixed: a desktop with NVENC crashed now and then when its size changed. The first Mac that connected to one found it. NVIDIA's driver
  has threads of its own, which crash if an encoder ends while there is another, so now the old one ends first.
- Done: more effort in H.264 for people whose connection is much worse than that of the others, if they don't get AV1. At
  1920x1080, text that scrolls is 5 to 7 dB better at 1 to 2 Mbit/s, and at 10 Mbit/s it is 3 dB better with 29% less data. Moving 3D gains
  1 to 3 dB. A picture takes 7 ms instead of 3.6. It isn't used above 2560x1600 or with fewer than four processors.
  - Someone alone on a slow connection without AV1 doesn't get it. x264 can't switch to it later, and starting with a setting
    that can made pictures on fast connections slower and up to 3 dB worse.
- Not measured again: the encoder of `rusty_h264`. Version 1.0 is still the newest one.
- Open until there is a computer for it: AMD and Intel GPUs, with the list in `docs/GPU-TESTS.md`. EC2 in us-west-2 offers neither anymore.
  An AMD server from Hetzner has a setup fee of 49 euros, which was too much. An Intel one costs a few euros for a day.
  Colfax lends both kinds for free, if it accepts the request.
  AV1 on GPUs and a computer with GPUs of two vendors wait for the same. The T4 can't encode AV1.
- Nobody here has a computer with Intel graphics, and none is expected. That part stays untested and says so.
- Done: the first run on a Mac, a MacBook Air with an M4 and macOS 27.2. Only the build and three tests needed changes, and
  nothing in the code for macOS did. All tests pass there, except four that need an NVIDIA GPU.
  - Works as a host, used from Chrome without a window on the same Mac: starting, listing and stopping, the picture at 3420x2214, all signs of an
    American keyboard, characters of other layouts and input methods, held keys, Command with other keys, clicks, double and
    right clicks, dragging, scrolling, text, rich text and images copied both ways, sound with the correct pitch, and only
    in the ear that it was for, also while the Mac is muted, and 20 MB sent both ways.
  - Works in the native client, which only watched the same Mac: the start window, the picture, the settings, full screen,
    and leaving with Command-Q.
  - A key takes 120 ms to be seen, as the median of 15, with the browser on the same Mac. The CPU encodes, and the picture is large.
  - Someone who controls a Mac from a window on that Mac would type into that window, which types again. Nothing stops that
    yet, so only watch there.
  - Full screen on a Mac doesn't take shortcuts such as Command-Tab for the desktop.
  - Not tested, because no Linux desktop and no second computer were at hand: everything that the native client sends,
    its clipboard and sound, the names of keyboard layouts, and a Mac seen from another computer. Also several monitors, devices,
    Safari, signing in with the keychain or Kerberos, how macOS asks for its permissions, which the terminal had
    already, and versions before 27.
- Decided: on AMD and Intel, Fae encodes with Vulkan Video if the driver has what Fae needs, and otherwise with VA-API, and
  otherwise on the CPU. NVIDIA keeps NVENC unless Vulkan Video measures as well. What Fae needs: low delay, a quality chosen for each
  picture, and a better quality for only some rows.
- Decided: H.265 is left out for now. It would be better with NVENC, but few can decode it. `gpu-video` 0.5 only offers a decoder for H.264, and browsers play
  H.265 only on some computers. AV1 already helps slow connections. Worth another look once `gpu-video` decodes it.
- NVIDIA works as before after these changes, also with several monitors and watermarks ([results](results/streaming-t4.md)). 4K had fewer
  frames than before, with the viewer on the same CPUs, and needs one on another computer.
- All screens were looked at again: the native client, the page on computers and phones, sign-in and the console, light and dark. Fixed
  among others: panels and bars that ran out of a phone's screen, times without a date below the console's charts, recordings and
  problems in words that people understand, a player that looks different from the desktop, and small windows. A computer's name or
  address alone now leads to the only desktop there. The Mac's menu bar has everything that Fae can do, and says "Fae". It was only
  compiled here, and nobody has seen it on a Mac yet.
- AMD's own library, AMF, isn't used. On Linux it needs a runtime from AMD that is installed separately, and Mesa's VA-API needs nothing more.
- Test: each format against H.264 on the same recordings, for size, sharpness of text, delay and
  load. A format that isn't better at anything is left out.
- Test: every earlier GPU test, on real AMD and Intel machines, including RHEL 8.
- Test: a computer with GPUs from two vendors uses the one the user picks.
- Done when: both match NVIDIA, or a gap is documented as impossible on that hardware,
  with your agreement.
- Closed on 25 December 2026, with your agreement, without having run on any AMD or Intel GPU. Still untested, and to be made up when there is
  a machine: everything on AMD and Intel, AV1 on GPUs, GPUs from two vendors in one computer, and decoding on a GPU in the native
  client. Until then the first two are untested, not known to work.

### Phase 11.5: Calls

Phase 7 brings the microphone and camera that this needs.

- Build: calls between the people in a desktop, with voice, and video for those who want it. They only
  exist inside the desktop. Nobody can be called, and nobody outside can join.
  Nobody's microphone or camera is on before they turn it on.
- Test: eight people talk without echo, and with less than 200 ms of delay on a good connection.
  The desktop stays as quick as without a call.
- Consider: live captions, and a transcript that searching can use when the call is recorded. They have to be
  made on the desktop's own server or on people's computers, so that no voices leave them.
- Build: recordings have the voices of a call too, and everyone in it knows that before they speak.
- Test: policies can turn off voice and video separately, and everyone sees who can hear them.
- Done: calls in browsers and in the native client. The desktop mixes the voices, so everyone gets a single sound
  with all the others in it, and never themselves. Cameras are passed on as they are, smaller when there are more than two,
  and not over connections below 1.5 Mbit/s. Policies decide with the actions `joinCall` and `showCamera`, and everyone may
  do both by default. A change applies at once, also to a call that goes on.
- Done: the native client removes echo and noise, and evens out how loud people are, like browsers do. That is
  `sonora`, which is written in Rust. Microphones for apps in the desktop get the same.
- Done: what microphones hear goes to the desktop in datagrams, each with the one before, as sound does in the other
  direction. Lost data doesn't hold it up any more.
- Measured on 4 cores, with virtual speakers and microphones and recorded speech, from one person's microphone to
  another's speakers, with the devices' own buffers:

  | | Delay |
  | --- | --- |
  | Two people, native client, same computer | 88 to 103 ms |
  | Eight people, native client, same computer | 109 ms |
  | Browser and native client, same computer | 137 to 144 ms, either way |
  | Native client, 80 ms round trip, 1% loss | 153 ms, and 270 before datagrams |
  | Native client, 200 ms round trip, 3% loss | 219 ms, and 321 before datagrams |
  | Browser, 80 ms round trip, 1% loss | 175 ms to it, and 211 from it |

  - Echo: with the speakers as loud in the microphone as they play, 26 to 65 dB less comes back.
  - Eight people in a call cost the desktop 17% of one core. A key press took 11.4 ms to the decoded picture
    during that, and 11.7 without a call.
- Tested: a call that was recorded has its voices in both players. Whoever is asked to join reads first that the desktop is
  recorded, and whoever is in a call is told when a recording starts.
- Speech to text was tried and isn't built. NVIDIA's Nemotron 3.5 ASR Streaming has 0.6 billion parameters and
  weights under OpenMDW-1.1, as its page says. Its version in ONNX with 8 bits had 7.4% wrong words in 501 words of
  read English, with punctuation. It is a download of 750 MB and needs 1.2 GB of memory.
  - `rten`, the engine in Rust that already reads the screen, runs it unchanged. But it needs two cores and
    254 ms for each 320 ms of speech. ONNX Runtime, which is C++, needs one core and 151 ms.
  - Live captions would therefore take more than one core from each desktop with a call, and the desktop should stay
    as quick as without one. A transcript that is made after a recorded call, when nothing else needs the CPU, would work with
    `rten` today. It is the way to go on, as an option that administrators turn on, because of its size.
  - Only read English was measured, not real calls, accents or other languages.
- Tested: cameras of the browser and of the native client, with pictures made up in software. The native client was in a
  second desktop for that, which gave it a camera.
- Not tested: real microphones, speakers, cameras and rooms; Safari and Firefox; calls on a Mac
  and on Windows; eight people with cameras; people who really talk at the same time.

### Phase 12: Release

- Build: signed packages, updates, accessibility.
- Build: an administrator can have desktops suspended, and later ended, when nobody has been
  connected for some time. Both are off by default. Suspended programs are frozen and stay in memory.
  Try this first with programs that use the GPU. Saving a desktop to disk is left out for now: a
  GPU's memory can't be saved reliably, and Linux only hibernates whole computers.
- Build: GPU limits per user where drivers allow. "Running it safely" promises
  these and idle timeouts, but no phase had them, so they were missed. Policies already limit how many desktops there
  are, and systemd can limit CPU and memory per account. Test those two under real load.
- Build: a standby gateway that takes over when the first one fails, so that people can still
  connect. Test: the first one is killed while people are connected and while someone signs in.
- Build: documentation, as a site made with Starlight that gets users and administrators
  going. It is concise, in correct English, and never writes about software as if it were a
  person. It has examples that work when copied, and screenshots where they help.
- Test: someone who has never used Fae installs it, shares a desktop and sets up sign-in with
  nothing but the documentation. Every example is run, and no link is broken.
- Test: clean install, update and removal on every supported OS. Updating keeps
  desktops running.
- Test: screen reader and keyboard-only use of both clients, with people who
  rely on them.
- Test: outside penetration test, license and codec patent review, and a public
  beta.
- Done when: every earlier test passes on the release build, with no serious bug
  open.

Results so far:

- Done: a `.deb` and an `.rpm` for Linux, `Fae.app` and `Fae.dmg` for macOS, and `Fae.msi` for Windows, which needs no
  administrator. All are made by a script in `scripts`. The Linux packages and their lists are signed, so `apt` and `dnf`
  update Fae like everything else. An update restarts the service and leaves desktops running.
- Done: `fae://` links open the app on all systems. It asks before it connects, because anyone can send a link and a
  desktop gets what people type and copy. A link can't bring options for the program.
- Done: documentation in `docs/site`, with pictures of the real program. Tests check that every command in it exists, that
  every policy and settings file in it can be read, and that every policy action is explained. The build fails on a broken
  link.
- Done: the panel can be opened and used without a mouse in both clients. All controls have names for screen readers.
- Tested: the commands of the installation page, in containers with systemd: install, set up the service, start a desktop,
  update while it runs, and remove, on Ubuntu 22.04 and 24.04 and Rocky Linux 8 and 10. That found missing recommendations for the
  drivers that draw without a GPU. Xwayland in Ubuntu 20.04 is too old for Fae, so Ubuntu 22.04 and Debian 12 are the oldest.
- Tested: the Windows app for the first time, in Wine. It installs, updates and is removed. It connects, shows a
  desktop and takes the mouse and the keyboard. That found two bugs that would have stopped it on every
  computer: it needed a library of the compiler, and it claimed that every desktop blocks screen capture.
- Tested: every page of the browser client, the sign-in page and the console with axe, in light and dark. The only finding left
  is a header above buttons without visible text, which has a name. Orca reads the native client, and speaks inside a
  desktop with its sound arriving at the viewer.
- Done: `fae daemon` gives one person an address for all their desktops, without root. They sign in from either client with
  a password of the daemon's own, because only root can check the password of an account. Then they open a desktop or
  start one. It speaks the managed service's protocol, so no client had to change. Unlike the service, it has no pools or
  console.
- Tested: the daemon as an ordinary user with the bare environment of `cron`, with both clients: sign in, start, choose
  between two, wrong names and passwords, a changed password, and a restart while someone was connected, after which the page
  came back by itself.
- Fixed: the app lost its first connection to a server when someone took more than ten seconds to compare the
  fingerprint. It now connects again once they have confirmed it.
- Size: the program is 89 MB, and was 99 MB before each crate became one unit of code. The build takes as long. Thin LTO doesn't
  make it smaller.
- Tested: the release build of Rocky Linux 8 passes `scripts/test-cluster.sh` with 120 people. A lost server's 18 people have
  another desktop after 18 s, and everyone is back 38 s after the gateway was lost. This machine has too little memory for 200.
- Not tested: packages on Debian and Fedora, because their servers can't be reached from the build machine. Everything about
  the Mac packages. Windows on a real computer. Installers with a real signature.
- Left, and needs other people: a key for the packages, an Apple Developer ID and a certificate for Windows. Someone new who
  installs with only the documentation. People who rely on screen readers. The penetration test, the license and
  patent review, and the public beta.
- Done: more than 60 frames/s. Each client says how many its screen can show, and the desktop draws as many as the fastest one, up to
  240, if a GPU encodes the video and the connection carries 30 Mbit/s or more. What the CPU encodes stays at 60.
- Tested: a desktop of 640x480 that was told to act as if it had a GPU sends 144.0 frames/s to a screen of 144 Hz, 239.5 to one of
  240 Hz and 60.0 to one of 60 Hz, with glxgears.
- Not tested: more than 60 frames/s with a real GPU, and in a client on a real screen. `xrandr` in the desktop still says 60 with
  Xwayland 23.2.6.
- Not planned: long runs on rented machines, because of what they cost. So nobody has tested days of load on a GPU.

- Time travel keeps as much as its owner wants, also forever, and one question goes through all of it.
  - What a desktop remembers stays when it ends, and expires by age. The owner's choice is in `time-travel.toml` in the state folder, and
    the account's next desktops go on with it. Turning it off stops it, and deletes nothing.
  - One recording for each day, so that opening one stays quick. The new one starts when nobody does anything.
  - On a full disk the oldest days go first, but only if that is enough. Otherwise it ends, as before.
  - `ask` without a recording is about all of them. The agent gets an outline of the windows and what fits the question's words, and can
    search up to five times. Only Fae reads the recordings. The agent gets no tools and no files.
  - Tested: a question in one desktop about another one that had ended, in the page and in the native client, wide and narrow.
  - A month with 412 MB of text, on 4 cores: 1.7 s for the outline, once, and 4.7 s for each search. One recording after the other, it
    took 3.2 s and 6.9 s.
  - Not tested: a model behind the agent. The agent in the tests is a script. Nor weeks of real use, or a real full disk.

- One service, as designed in "One service" above.
  - Done: `fae start` asks how to sign in the first time, starts the person's own service, and prints `fae server:32`. That goes straight
    to the computer, and SSH is only for `ssh://`. A desktop's own port and the services share one way of signing in: OAuth, PKI, a
    password that is never sent (OPAQUE), or an SSH key. Browsers send the password to the page's own server over HTTPS.
  - Done: `fae allow`, `block`, `user`, `group`, `alias` and `auth`. The console does the same under Users and Authentication, for one
    person's own service and for a managed one. Both change the same files by the same rules, so nobody can lock themself out.
  - Done: on a managed server, people can open others' desktops where the owner lets them. Blocks end connections within seconds.
  - Done: one-time links identify their holder for one desktop. `context.oneTimeLink` lets a policy forbid them.
  - Tested: all four ways with the native client or a browser, with a small OAuth provider made for the test and real certificates. A
    guest, a desktop password with wrong tries, blocking someone who is connected, one-time links, both consoles.
  - Not tested: a real OAuth provider with this new setup. Smart cards with one's own service. The Mac and Windows apps against it.
  - Not built: OAuth and PKI for desktops that a Mac or Windows computer shares. Visitors who ask to be let in. SSH keys in browsers,
    which can't use them.

- The documentation, rewritten page by page for the people who use Fae, with cropped and labelled pictures.
  - Built with it, because the documentation describes them:
    - Ctrl Alt Enter covers all monitors, and Ctrl Alt Shift Enter only one. On a Mac, these are Ctrl Command F and Ctrl Shift
      Command F. This replaces the setting "Use all monitors" of Phase 8. Tested on X11 with two monitors, not on Wayland, Windows
      or a Mac. On X11, Fae doesn't notice if the window manager ends full screen.
    - Uploading whole folders. Tested in Chromium and with the client on X11: 1000 files, 500 MB and a connection lost in the middle.
    - Drag and drop on Wayland, which winit doesn't have. Tested on sway, GNOME, KWin and Weston, and from GNOME's and KDE's file
      managers. Not tested with a window on a second monitor. On GNOME without Xwayland, Fae's own text fields can't paste from other
      programs any more.
    - One "Upload" button, with a menu for files or a folder. On a Mac, one dialog offers both, but nobody has opened it yet.
    - Pausing and resuming transfers, which also go on after a lost connection instead of starting over. Tested in Chromium and with
      the client on X11, by comparing 500 MB files and a folder of 212 files. Not tested in Firefox and Safari, on Windows and on a Mac.

- A history of the clipboard. Ctrl Alt V (Ctrl Command V on a Mac) shows it as cards on glass over the desktop, in both clients.
  - Done: cards with text, rich text, tables, code, links and pictures, and the desktop, program and time they came from. Pasting,
    searching, groups, editing, and settings. Nothing in a card is ever fetched. A card that nobody edited is pasted as it was copied.
  - Cards are in Fae's typefaces, or in the one that the text was copied in, if the computer that shows them has it.
  - What is on the clipboard now is the first card, also if it was copied on the person's own computer. The desktop only gets that, and
    the history only keeps it, once they paste it. Of the browsers, only those based on Chromium can show it, after asking once.
  - It keeps what someone copies in a desktop, and what they paste into it. In a shared desktop, a copy belongs to who typed or
    clicked last, and only if they may copy out. What a password manager marks as secret is left out.
  - It is on the server, one for all desktops of an account, or on the person's computer or in their browser. Guests only have the
    second. Files are encrypted with AES-256-GCM.
  - "Your sign-in": the server has the key, beside the history. Whoever controls the server or the account's files can open it. It
    protects copies of the history without its key.
  - "Your certificate" or "Your devices": only clients have the key, wrapped for each one with HPKE, or RSA-OAEP. A new device
    shows a code, and one that has the key lets it in. A certificate that can only sign can't open it, nor can one in the stores of macOS
    and Windows or with P-384, so those computers get a key of their own. The desktop still sees what is copied in it, and the
    server still serves the page to browsers. A removed device keeps the key it had.
  - Policies: `keepClipboardHistory` turns it off or demands a certificate. Copying out is checked again for the desktop that a card is
    from, and pasting in for the desktop it goes to. A policy file from before this has no such rule, so the history is off with it. The
    audit log says that a history was opened or changed, never what is in it.
  - Limits: 1000 cards and 512 MB together, 32 MB for each, 100 groups, and 1 day to 1 year.
  - Measured with the release build of `fae-clippings` on this computer: 5.9 ms to keep a text, 77 ms for a picture of 1.7 MB with
    its preview, 186 ms for 32 MB of text, and 8.4 ms to list and open 1000 cards.
  - Tested with both clients on X11: copying in two desktops and pasting an older card into the other, 16 copies in two desktops at
    the same time, restarts, a guest, policies for each rule, a password manager's mark in the desktop and on one's own computer,
    allowing and removing a browser, both ways of unlocking and back, and no plain text on disk or in the browser's storage. Pasted
    rich text is the same bytes as the copied. Certificates in a file and on an emulated smart card, both with P-256.
  - Not tested: a Mac, Windows, Wayland, Firefox and Safari, a real smart card, an RSA certificate with a running desktop, the
    history behind a gateway, one that is full, and screen readers. The client compiles for Windows. For a Mac, only
    `fae-clipboard` was checked.
  - Known: editing a table loses its borders and widths, and editing text with pictures loses those. A browser that opens desktops at
    their own ports counts as a device for each. Changing where the history is kept doesn't move its cards. Copying something
    again after going back to "Your sign-in" can make a second card.
  - Behind a gateway, each server has a history of its own, because it is among the account's files there.

- Desktops on Wayland: GNOME 50 and KDE Plasma 6.6. Ubuntu 26.04 has no GNOME on X11 any more, so `fae start` found nothing there.
  - `fae start` finds the sessions in `wayland-sessions` too. If a desktop is there for both, it takes X11 as before, so nobody's
    desktop changes with an update. It names the package if a program is missing.
  - KDE, and in principle every other compositor that can run in a window, runs inside Fae's own compositor. Special for KDE are only the
    keymap, which it doesn't take from its window, and the name of the app in front (`plasma.rs`).
  - GNOME 50 can't run in a window. `gnome-shell --headless` is its own compositor, and Fae asks it for the picture with PipeWire and gives
    it the input, as it does for a GNOME that someone shares (`gnome_desktop.rs`). Fae plays the parts of GNOME's session that need
    systemd. A small extension, only for this desktop, tells which app is in front. The settings that turn the lock screen off are
    only for this desktop too.
  - Both have a message bus of their own, so several run at once for one account. They need no root, no login screen and no systemd.
  - Where the person has a systemd, GNOME gets one of its own, in a part of the person's (`own_systemd.rs`). Snaps, terminals and
    GNOME's services ask it to start programs, and the person's own doesn't know this desktop. It doesn't start the person's timers and
    sockets again, and ends everything in it when the desktop ends. It needs cgroups 2. Without it, the desktop starts as before, and
    snaps don't.
  - The store for passwords and GNOME's search for files exist once for each person. Desktops pass on what programs ask to the one that
    runs already (`persons_services.rs`), and start one if there is none. Two desktops of which neither finds one still start two searches.
  - Tested on Ubuntu 26.04 with an NVIDIA GPU: Firefox as a snap, Ghostty, Chrome, two desktops at once, a program that doesn't want to
    end, killing Fae, and starting without systemd. Chrome's first page took 25.9 s when it waited for the store, and takes 0.4 s now.
    Stopping takes 0.47 s, and took 0.41 s.
  - "Sharper text" also makes things twice as large in GNOME on Wayland on a screen with twice as many pixels, so they stay as they were.
    The client says how large, and Fae takes the nearest that GNOME can do. GNOME forgets it with each new size, also what someone chose
    in its settings, so Fae gives it back, also after the desktop was stopped and started again. Tested with 140 new sizes in two desktops, a scale chosen by hand, and two monitors. Not tested
    on a Mac, and on several monitors GNOME still forgets it.
  - If the store is locked, the question for its password appears in the desktop where a program needs it, and
    not in the session where the store runs. Tested with a store and a second session made up for it: the right and a
    wrong password, Escape, and a program that ends while it asks. The other session gets its own questions as before.
  - The question for an administrator's password, such as when the App Center installs something, went to the computer's monitor if
    someone was signed in there. The system lets one GNOME ask for each login, but whoever asks for a single program comes first. So Fae's
    extension registers GNOME's window for each program with a window here. Tested with requests that were cancelled, on GNOME 50. It needs GNOME
    45 or newer, because the extension does. Not covered: programs without a window that GNOME didn't start itself.
  - Someone who starts Fae over SSH has it in a part of the system from where only root can move programs, and snaps
    didn't start. Fae now asks the person's systemd to move it first. Tested with a login in a container, and with Firefox and
    the App Center in a desktop that wasn't started from one.
  - Not tested: other distributions with systemd, two desktops that ask for the password at once, and
    logging out there while a desktop goes on. KDE has no systemd of its own yet, so snaps don't start in it on Wayland.
  - Tested in a container with Ubuntu 26.04, as an ordinary user, without a GPU:
    - Both: starting, stopping, logging out, two desktops at once, an account with a very long home folder, and killing Fae, which
      leaves nothing behind. Typing with umlauts, the mouse, scrolling, touch in Chromium, a new size for the window, and sound.
      The clipboard with text, rich text and pictures, also with X11 programs. The clipboard's history with the app and its icon, older
      cards pasted into an editor and terminals, and a password manager's mark. An AI agent that clicks and types.
    - GNOME: two monitors, twice the scale, and sound from programs that only know PipeWire. A crash of the shell ends that desktop only.
    - KDE: after a crash, its compositor starts again with the apps still open. The panel doesn't come back without systemd.
    - Xfce and a single xterm on Ubuntu 24.04 work as before.
  - Measured on 4 cores without a GPU at 1920x1080, with the viewer on the same computer. Frames per second, and the load of
    the whole computer in percent of one core:

    | | Scrolling text | Video 720p60 | glxgears 1280x720 |
    |---|---|---|---|
    | GNOME 50 on Wayland | 48, 291% | 42, 327% | 44, 332% |
    | GNOME 46 on X11 | 58, 268% | 41, 295% | 33, 296% |
    | Plasma 6.6 on Wayland | 53, 127% | 57, 224% | 60, 273% |
    | Xfce on X11 | 57, 124% | 57, 221% | 60, 267% |

    GNOME draws with OpenGL on the CPU, on both. At 1280x720, GNOME 50 has 59 frames/s.
  - Not working:
    - KDE has one monitor. Its own settings for keyboard layouts do nothing, because the layout comes from whoever types.
    - Ubuntu's terminal, Ptyxis, doesn't open in a container without systemd, because it asks systemd to start its shell.
    - GNOME needs `/tmp/.X11-unix` to belong to root or to the person. In a container for several people it may belong to the first.
      Fae says so.
    - A picture that was copied in KDE and is read by an X11 program has other bytes than the original. Why isn't known.
    - GNOME can't be told which GPU to use for one desktop. It takes the one that a udev tag names, or picks one itself. Fae asks it over
      Wayland (`drawing_gpu.rs`), uses the same one, and refuses to start if `--gpu` names another.
      Decided against: hiding the other GPUs from GNOME. That needs root, or breaks `sudo` in the desktop. The right place for a
      choice is GNOME itself.
  - On a GPU, GNOME's pictures stay in the GPU's memory until they are encoded, and so do those of a Wayland desktop that someone
    shares with `fae start :0`. Fae offers PipeWire what its GPU can read, and copies each picture once on the GPU, because several
    monitors and watermarks need that. NVIDIA's driver doesn't make programs wait for each other, so they take turns with timelines
    (`turns.rs`). If the GPU can't read a picture, the next ones come through the main memory.
    - Tested without a GPU, with a program that offers pictures as GNOME does: agreeing on the format, with PipeWire 1.0 and 1.6, timelines
      that arrive, and going back to the main memory. GNOME 50 on the CPU works as before.
    - Tested on a Tesla T4 with Ubuntu 26.04 and GNOME 50, with a 1080p video at 60 frames per second and the app on the same computer:

      | | In the GPU's memory | Through the main memory |
      |---|---|---|
      | Frames per second | 60.0 | 59.8 |
      | CPU, Fae and GNOME | 14% and 6% | 79% and 26% |
      | Fae's memory | 343 MB | 10 GB (fixed since, not yet tested on a GPU) |

      The pictures were whole. Suspending the desktop after a minute and waking it work. At 4K, 34 frames per second arrived, but the
      app had to decode on the same four processors, so that says little about the server.
    - Not tested: `--gpu` with GNOME, the udev rule, two monitors, watermarks, a new size, and KDE.
  - `fae start` over SSH hung with GNOME (found and fixed on December 29). SSH leaves `SSH_CONNECTION` in the environment, and with it the
    sound library inside GNOME asks GNOME's own X server for a sound server before GNOME can answer it. Desktops no longer get SSH's variables.
    If a desktop doesn't answer within ten seconds, Fae no longer waits for it. Tested over SSH in a container with Ubuntu 26.04 without a
    GPU: GNOME 50 and Plasma 6.6 started within 8 seconds, and video, scrolling and typing arrived in the app on the other side.
  - The app draws without the graphics driver wherever that only imitates a GPU. It did so only with Vulkan's imitation; with only the one for
    OpenGL, as in a small Ubuntu 26.04, it drew everything through the driver. KDE at 1920x1080, app and desktop on the same four cores:

    | App without a GPU, software OpenGL only | Before | Now |
    | --- | --- | --- |
    | Video | 57.0 fps, 182% of a core | 60.1 fps, 23% |
    | Scrolling | 38.4 fps, 146% | 44.0 fps, 22% |
    | Typing, mean delay | 36.5 ms, 21% | 24.9 ms, 6% |
  - Not tested: any GPU (see `docs/GPU-TESTS.md`), a computer where someone is signed in at the monitor, desktops of the managed
    service, sway and other compositors, input methods for Chinese and Japanese, scaling in KDE, GNOME 47 to 49, `fae channel`,
    and policies and watermarks on these desktops.
  - Rocky Linux 8 passes the server's tests and starts a program on X11 with this change.

- Limits for each person, with `CPUQuota=150%` and `MemoryMax=700M` for `user-.slice` in systemd 255 on four cores. Two people
  signed in through the service. Their desktops were in the slices of their own accounts, so Fae needs nothing for this:
  - One person wanted eight cores and got 155% of one. The other kept the 101% of a core that they used before.
  - A program that wanted 1500 MB was ended by Linux. The desktop, Fae and the other person's desktop kept running.
  - Untested: cgroup v2, which newer systems use, containers, and how smooth the other person's picture stays.
- GPU limits for each person are left out for now. NVIDIA limits graphics memory for each cgroup with MPS, from Linux 6.14 on, and
  the administrator has to set it up. It has to be set on the innermost cgroup, so a limit for a person's slice may not count. Nothing
  here could be tried without a GPU.
- A second gateway: it has a copy of the first one's settings, key and certificate, and `keepalived` moves one address between
  them. Fae needed no new code. Two addresses under one name are worse: people would reach either gateway, and someone who
  goes to a provider to sign in could come back to the other one.
  - `scripts/test-cluster.sh` with 40 people, and 5 more who were signing in when the first gateway was killed: all 45 had a
    desktop 31 to 41 s later, and the 40 had the same ones as before. This includes 3 s until the address moves, 10 to 12 s until clients notice, and
    15 s for typing a password.
  - `keepalived` 2.2.8 with the settings from the documentation moved the address in 3 to 5 s, when the service had ended and
    when the network was unplugged. It stayed where it was when the first one came back. This was tried with a web server
    in place of Fae.
  - People sign in again, because sessions are only on the gateway where they signed in.
  - Untested: both together on real computers, browsers, sign-in with a provider, and two gateways that both turn servers on and off.
- Unused desktops: they are suspended, and later ended, after times that an administrator sets in `/etc/fae/idle.toml`. People can set
  them for their own desktops in `~/.config/fae/idle.toml`. Both are off by default, and where both files have a time, the shorter
  one counts.

  ```toml
  suspend-after-minutes = 60
  end-after-hours = 72
  ```

  - **Suspended programs stop computing.** A computation overnight stands still until someone connects, and what a program downloads
    may break off, because the other side gives up. Fae can't tell whether a program does something useful. So an administrator
    who turns this on has to tell people.
  - Unused means that nobody is connected, no agent is working and no recording is running that someone started. Being busy doesn't
    count as being used. A browser tab that stays open does. What the desktop remembers for going back in time doesn't.
    An agent that waits for a permission doesn't count as working.
  - The time counts from when the last one left, or from the desktop's start if nobody ever came. Each desktop counts by
    itself, so a restart or an update of the service changes nothing. A change of the clock doesn't either.
  - Suspending stops all programs of the desktop with `SIGSTOP`, and `SIGCONT` wakes them as soon as someone has signed in. Parents
    stop before their children and wake after them, so that shells don't notice. The control groups of Linux can freeze too, and
    that worked as well, but an ordinary user can't make one without systemd's help, and Rocky Linux 8 doesn't have the kind that can.
  - Programs that detach are found because Fae adopts them (`PR_SET_CHILD_SUBREAPER`). Fae itself, its X server and its helpers go
    on, so nothing of Fae waits for a frozen program there. A small helper process wakes the programs if Fae crashes or is killed.
  - Not suspended: what someone has stopped already, what a debugger controls, and what belongs to another user, as after `sudo`.
    Shared screens (`fae start :0`, Windows and macOS) are neither suspended nor ended.
  - `fae list` says "(suspended)". The audit log has `suspended` and `ended unused` with `unusedMinutes`. Settings are read again every
    few seconds. If a file is wrong, what it said before still applies, and the desktop's log says so.
  - Tested without a GPU, as an ordinary user, on Ubuntu 24.04:
    - Xfce with Chrome, LibreOffice and a terminal, suspended for more than five minutes: the video, the sound and the same WebSocket went
      on, and so did the terminal's command. A job stopped with Ctrl+Z stayed stopped. Copying into the browser works after waking.
    - GNOME 46, GNOME 50 and sway on Wayland, and a container with `fae start --image`: all stop and go on. Typing in GNOME works after it.
    - Killing Fae while a desktop is suspended leaves no program behind that is frozen. `fae stop` takes 0.1 s.
    - People who came 300 times while the desktop was being suspended over and over never got a frozen one.
    - A gateway with two servers and three people, whose service was killed and started again in between: all three desktops were
      suspended on time, were still found, and woke with their programs.
    - The same three with `end-after-hours = 1`: they ended after an hour, no program was left, and the audit log has it.
  - Measured with a debug build on 4 cores: Xfce with 55 programs stops in 24 ms and wakes in 4 ms. A browser shows the picture 0.2 to
    0.4 s after opening the link, as with one that isn't suspended. The programs go from 27% of one core, for a video, to nothing,
    and Fae and its X server take 0.25%. Memory isn't freed: 688 MB for the programs and 236 MB for Fae and its X server.
  - Known:
    - Memory stays used, also the GPU's. Without memory pressure, nothing is swapped out.
    - tmux that was started in the desktop is suspended too, also for someone who uses it over SSH.
    - Whoever owns the desktop can wake their programs with `kill -CONT`. This saves resources, it isn't a lock.
    - Nobody is warned before a desktop ends, and unsaved work is lost. The console doesn't show that one is suspended.
    - Fixed since: with Ubuntu 24.04's WirePlumber 0.4, GNOME on Wayland stayed black, because it doesn't know `--profile`.
  - Not tested: any GPU (see `docs/GPU-TESTS.md`), KDE, Rocky Linux 8 and 9, waking after more than six minutes, a real computer
    that sleeps, a recording or an agent in a running desktop (only in unit tests), and macOS. It compiles for Windows.
- [ ] Faster than other remote desktops by at least 20% where that can show: frames, delay, and the load of both computers.
  - [x] The app and the page on computers without a GPU. With the desktop and the app on the same 4 cores, the app shows 51
    frames per second of a 1080p video instead of 3.5, and the page 48.8 instead of 41. Selkies shows 60, with less of the CPU.
  - [x] The numbers about the picture count dropped frames, and show the load of the server and of this computer, and what decoding
    takes. Not tested: any GPU. Macs, and AMD's and Intel's GPUs on Windows, don't say theirs, and browsers say nothing.
  - [x] The numbers with a graph for each, and a choice of which ones show. Only the frames at first. Not tested: glass on a GPU.
  - [x] What stays still becomes exact sooner on fast networks. Video still gets at most 50 Mbit/s, but the original pixels of a still
    picture get as much as the last five large pictures have shown that the connection carries. Right after connecting, Fae uses what
    the last two have shown too, instead of only trying a bit more every half second. A photo with noise at 1920x1080, through Docker's network,
    without a GPU: exact 350 ms after it appears instead of 610, and the first one after connecting 370 ms instead of 1260. The first
    150 ms are the wait for whether it stays still. Not tested: a real network with 1 or 10 Gbit/s.
  - [x] Fae no longer thinks that a slow line carries more than what has arrived. A few seconds after it had found the limit of a line with
    20 Mbit/s, it went up to 50 in steps, because the video needed less and nothing got stuck. The next busy scene was too much for the
    line then. Now a line that was too slow once gets at most half more than what arrives. A 1080p video at 20 Mbit/s and 80 ms, two runs
    of 42 seconds each: 57 frames per second instead of 54, and 95% of the pictures are there and confirmed within 126 and 170 ms instead
    of 226 and 233. With 1 Gbit/s it still shows 60, at 1 ms and at 80 ms. The first busy scene after connecting can still be too much.
  - [ ] Exact pixels all the time on fast networks: rows are filtered as in ZPNG and compressed with Zstandard. Fae finds out by
    itself when the connection and both computers are fast enough.
  - [x] Connections with 50 Mbit/s and more get H.264 that is quick to make and to decode: simpler packing (CAVLC), no smoothing of
    edges, and a fixed quality. On one core, a picture of a video takes 3.6 ms to encode instead of 7.1, and 2.1 ms instead of 4.5 to
    decode. Noisy photos need twice as much data.
  - [x] Fewer copies. The server swaps pictures instead of copying them, the app writes them straight into the memory of the window,
    and the page lets the browser draw whatever moves. A 1080p video with 60 frames per second, with the desktop, the video player and
    the viewer on the same 4 cores without a GPU: 59 frames per second reach the app instead of 41, and it stutters 5 times per second.
    Selkies has 59 and 1.4.
  - [x] What moves in the page is a video element under the canvas, which takes less of the CPU. Removed again, because
    the two weren't always in step.
  - [x] Exact pixels are packed as in ZPNG with Zstandard instead of PNG, by a crate of our own. Small changes on fast connections
    are sent only like that, without a video. Recordings from before show no exact pixels.
  - [x] The server copies, compares and converts only rows that a program has changed, and the app makes only those. The delay from
    a key to its letter in the app went from 32.6 to 27.2 ms (Selkies: 29.5).
  - [ ] At least 20% better than Selkies in everything. Not reached. On 4 cores without a GPU, over a connection without limits, with
    1080p at 60 frames per second:

    | | App | Chrome | Selkies |
    |---|---|---|---|
    | Video, frames per second | 60.1 | 59 | 58.8 |
    | Stutters per second | 0.4 | 1.4 | 2.0 |
    | Scrolling, frames per second | 37 | 34 | 38 |
    | Key to screen, mean | 20.5 ms | 27 ms | 25.5 ms |
    | Server's CPU, video and typing | 55% and 5% | 58% and 6% | 70% and 20% |
    | Viewer's CPU, video and scrolling | 20% and 28% | 52% and 61% | 35% and 24% |
    | Server's memory, video | 390 MB | 355 MB | 331 MB |

  - What a test on EC2 with a Tesla T4 has shown, where Selkies is faster at most things:
    - [x] The estimate of the connection's speed never rose again after a slow time, because of a rounding error. It does now.
    - [x] When GNOME started again after a crash, the desktop became 5120x2880. It keeps its size now.
    - [x] With an NVIDIA GPU, pictures from the main memory filled all memory, also with `fae start :0`.
    - [x] Small changes, such as letters, started the whole picture's sharpening again on slower connections. They are sent alone now.
    - [x] Scrolling in LibreOffice with a GPU had 8.6 frames per second, and 18.8 with Selkies. The desktop itself drew no more: GTK 3 had
      Xwayland make about a small texture for each piece of text. GTK 3 draws its windows itself now if there is a GPU. An X server that
      draws like that, but in software, went from 2.7 to 57.3. Not tested on a GPU.
    - [x] The same helps without a GPU, so it's set on every X11 desktop: 34.8 frames per second instead of 31.4 in LibreOffice, on average
      in five runs each, and Xwayland needs 27% of a core instead of 59%. Every picture that the desktop draws reaches the app.
      After that, in two runs each in turns, on a day when this computer was slower than for the table above:

      | Scrolling | App | Chrome | Selkies |
      |---|---|---|---|
      | Frames per second | 37.7 | 34.2 | 29.5 |
      | Server's CPU | 71% | 68% | 103% |
      | Server's memory | 324 MB | 384 MB, before the change below | 433 MB |
      | Viewer's CPU | 31% | 53% | 24% |
      | Viewer's memory | 264 MB | 536 MB | 591 MB |
    - [x] GNOME on X11 started again there. NVIDIA's driver doesn't give it the pictures of windows in Xwayland, and GNOME's own way around
      that ended it when a window changed its size. It gets them now (`docs/GPU-TESTS.md`, number 23).
    - [ ] A key took 51 ms with a GPU and 40 ms without one, and 33 ms with Selkies. On an NVIDIA GPU, it now takes 10 ms with GNOME on
      Wayland and on X11. TigerVNC had 21 ms and Selkies 25 ms there, in one session each.
    - [x] A video on a GPU used 51 Mbit/s for a slightly better picture than Selkies made with 5. It is about 10 now.
    - [ ] The goal is to be ahead of the best of the others in each measure, by 20% where that can show, and never behind Selkies.
    - [x] A video in GNOME on Wayland had 52 frames per second. It has 60 now (`docs/GPU-TESTS.md`, number 23).
    - [ ] The server's CPU load for a video on a GPU is 15%, and 5% with Selkies.
    - [x] In Chrome without a GPU, some blocks changed one or two pictures before or after what was around them: 12 times in 40 seconds
      on a slow line. They were in a canvas, above a video element with what moves, and nothing says exactly when a browser shows
      which. One canvas shows everything now, as with a GPU. The server also says now when something has changed that has the same
      color details, because the page showed that too late.
      Not once in 160 seconds on a slow line and 80 on a fast one.
    - [x] Without a GPU, Chrome made a whole copy of each picture of the video to draw it, and kept 64 of them. The page works out the
      colors itself now, in WebAssembly, and only where something looks different from before. Chrome needs 511 MB for a video
      instead of 1000, and 57% of a core instead of 74%. It shows every frame that the desktop draws.
      Scrolling takes 53% instead of 72%, and a key 26.5 ms instead of 29.3, on average of 120. Not tested in Firefox and Safari.
    - [x] Working out the colors of a whole picture takes 1.8 ms in WebAssembly instead of 4.0, with 16 instead of 32 bits for
      each number. No color is off by more than 1 of 255 from before. In a video, the page's own thread takes 25% instead of 27%.
    - [x] Browsers put decoded pictures straight where WebAssembly needs them, without a copy in between. For scrolling, Chrome needs 62%
      instead of 65%, and 18 MB less. Not tested in Firefox and Safari.
    - [x] The video test was unfair by chance: the player threw frames away itself, depending on when it started. It now follows the
      screen, and starts ten times for each product. Frames per second without a GPU, with everything on four cores: the app 56.5,
      Selkies 52.2, Chrome 47.3. The viewer shows all that the desktop draws. The frames follow the load of server and viewer together:
      98%, 117% and 122%.
    - [x] Without a GPU, the encoder's thread reads the desktop's picture straight from Xwayland's memory, a strip at a time, instead of
      another thread copying all of it first. Chrome shows 44.8 frames per second in the video instead of 40.3 (twice ten starts each, in
      turns, on a slower moment of this computer than above), with the same load and 7 MB less.
    - [x] Pages without a GPU work out colors for four rows of blocks at a time and put them on the canvas at once, so that they stay in
      the CPU's cache. While scrolling, Chrome takes 63% of a core instead of 68.5%. In a video it is 50% instead of 50.5%, which is within
      the noise (each twice, in turns).
    - [x] The server uses one thread to compare and convert pictures up to 1920 x 1080, and up to four for larger ones. In a video that
      Chrome shows, it takes 62% of a core instead of 65.5%, and the frame rate is as good (53.2 and 51.8, ten times each in turns). Not
      measured with 4K.
    - [x] All three again after these changes, without a GPU, ten starts of the video each: the app shows 55.6 frames per second, Fae in
      Chrome 49.4 and Selkies 48.7. The server takes 65.5, 63.5 and 82.5% of a core, the viewer 26, 51 and 36.5%. The two runs of Fae in
      Chrome were 51.3 and 47.5, so it is not ahead of Selkies for certain.
    - [x] Scrolling again for all three without a GPU, two sessions with three times 5 seconds each: Fae in Chrome shows
      36.5 frames per second, Selkies 35.2, and the app 37.0 in its first session. Its second one failed, see below. The server takes 65%
      of a core with Fae and 100% with Selkies, the viewer 30% with the app, 50% with Fae in Chrome and 25% with Selkies.
    - [x] Why Chrome's decoder needs 17% with Fae while scrolling, and 8% with Selkies. By default, Selkies sends 4 Mbit/s and no more,
      and its text is smeared while it moves: 22 to 24 dB, and 42 dB with Fae. But with `--rate-control-mode=crf --video-crf=14`, Selkies
      has the same 42 dB, sends 12 to 13 Mbit/s, and its viewer needs hardly more. Fae sent about three times as much per picture. x264
      only looked 16 pixels around each block, and text moves 48 to 152 pixels from one picture to the next.
    - [x] Fae now finds out how far the picture has moved up or down, and x264 looks there too. With 90 recorded pictures of scrolling:
      22 KB instead of 158 for each on a fast connection, and 15 instead of 106 on others, with slightly better quality. Encoding takes
      1.9 ms instead of 2.5, and 3.8 instead of 6.0. Decoding takes a third as long.
    - [x] Scrolling in the desktop, six times 5 seconds each, with Selkies at the same quality: Fae in Chrome shows 32.0 frames per second,
      Selkies 27.0. The app showed 33.0 in five runs and stood still for a moment in the sixth (15.2). The server takes 56% of a core and
      108% with Selkies. The viewer takes 38% (50% before) in Chrome, 18% (30% before) with the app and 29% with Selkies.
    - [x] AV1 finds text that was scrolled by itself: 12 KB for each picture with all of the color, and 82 KB for a whole one.
    - [ ] The same for NVENC, and for scrolling to the side.
    - [x] The video again with Selkies at the same quality (`--video-crf=20`: 42.3 dB of light, 42.6 with Fae; all colors 30.5 and 33.7).
      Selkies then sends 45 Mbit/s, and Fae 18. Ten starts each: the app shows 49.9 frames per second, Fae in Chrome 48.7, Selkies 47.4.
      The server takes 67.5, 65 and 86% of a core, the viewer 26, 51 and 40.5%. By default, Selkies has 38.2 dB with 5 Mbit/s.
    - [x] Why the frame rate of the video differs so much from start to start (42 to 60) with the same load: GNOME loses the
      frames. The player hands over 60 each second, and GNOME needs about 12 ms of a CPU for each picture. When this
      computer is slower for a while, GNOME is late, whichever product is used. Two hours later there were 58 to 60 with all.
    - [x] Tried: converting only the blocks that changed (12% of the film's picture, not 64 to 84%). The conversion went from
      2.4% of a core to less than 0.8%, but reading and comparing the picture took 1% more, and the encoder's threads took
      as much as before (38 to 39%). Not kept.
    - [x] What is left of the server's CPU with the video: Xwayland's copying 22 to 24% (three copies for the programs, one for
      itself), x264 about 25%, reading and comparing the picture about 10%.
- [x] Less memory for the server. Without a GPU, Mesa and LLVM are opened only when something has to be drawn, which a desktop on
  X11 never needs. x264 no longer asks for huge pages. 306 MB became 239 MB, and the CPU's load for the video 60% became 55%.
  Not tested with a GPU, but Weston and Sway as Wayland desktops draw correctly without one.
- [x] All three again at the same picture quality, the video twice with five starts, scrolling six times 5 s:

  | | App | Fae in Chrome | Selkies |
  |---|---|---|---|
  | Video, frames per second | 59.7 | 54.9 | 58.6 |
  | Video, stutters per second | 1.0 | 5.5 | 2.6 |
  | Video, server's CPU | 64.5% | 64% | 73.5% |
  | Video, viewer's CPU | 24.5% | 50% | 38% |
  | Video, server's memory | 239 MB | 237 MB | 361 MB |
  | Video, viewer's memory | 267 MB | 538 MB | 582 MB |
  | Scrolling, frames per second | 37.3 | 38.1 | 32.7 |
  | Scrolling, server's CPU | 57% | 58% | 99% |
  | Scrolling, viewer's CPU | 19% | 36.5% | 26% |
  | Scrolling, server's memory | 245 MB | 243 MB | 425 MB |
  | Scrolling, viewer's memory | 263 MB | 518 MB | 585 MB |
    - [ ] The app's second session showed nothing new for 5 seconds, and then 16 and 23 frames per second with a gap of 1.7 seconds. The
      viewer had twice the usual memory, so Chrome may still have run beside it. Three more sessions of the app were fine (32 to 39). One
      session in Chrome stood still for 0.6 seconds, with 19 frames per second. The app also had a gap
      of 0.3 seconds once later. In 24 pairs of runs that counted the desktop's own frames too, the viewer always showed all of them, and
      nothing stood still. So it may be LibreOffice itself. The cause isn't known.
      200 seconds of scrolling in the app, with the desktop's frames counted too, had no gap longer than 65 ms.
    - [ ] In Chrome without a GPU, the page's thread takes 22% for a video, and about 9% with Selkies. It gives whole pictures to a video
      element, which can't show a video and original pixels in one picture. Fae's pictures always have some of both: while the video
      plays, none of 400 came from the video alone. Chrome copies each finished picture again to show it, which takes 4.6%.
    - [x] The server kept a texture as large as GNOME's first screen, and memory that x264 asks for but doesn't use. With the app it needs
      317 MB for a video instead of 427, and 324 for scrolling instead of 434 (Selkies: 331 and 433), as fast as before.
    - [ ] Chrome, the app and Selkies all show about 50 frames per second at 20 Mbit/s and 80 ms, through a program that delays data
      like such a line. Whether that program is the limit isn't known.
    - [x] `fae start` chose Openbox although GNOME was there too. What the person has chosen always comes first now, and then whole
      desktops before window managers.
  - [ ] 120 frames per second and more without a GPU.
- [ ] (Done in `docs/site/src/content/docs/performance.mdx`, mostly one session each. Without a GPU, films on slow connections, 4K and 120 frames per second are missing for the others. What needs work in Fae: a 4K film has 46 frames per second with a GPU and Selkies 60. With 40 ms of delay, a film takes 5.4 Mbit/s instead of 10. Typing in the app with 5% loss takes 149 ms, and 54 in Chrome. Without a GPU, a film fell to 13 to 27 frames per second on some connections in single runs.) A comparison with Selkies, KasmVNC and TigerVNC in the documentation: frames, dropped frames, delay, data, and the CPU, GPU
  and memory of both computers. One test is on a fast local network, where KasmVNC uses QOI, with 60 and with 120 frames per second.
- [ ] 4K at 60 frames a second, for the same products, with a GPU.
- [ ] Poor networks, for Fae and every product it is compared with. The picture has to adapt without
  freezing. Count freezes and measure the delay of a key, the frame rate and how readable text is:
  - Packet loss (1% and 5%), jitter (30 ms), and round trips of 150 ms and 250 ms, one at a time and
    together.
  - 500 kbit/s: typing and scrolling in LibreOffice Writer and Calc, and menus. Office work has to
    stay smooth.
  - Bandwidth that suddenly drops and comes back.
- [ ] The whole delay from input to screen, for the same products: keys, clicks and moving the
  mouse. The goal is less than 20 ms on a local network. What the keyboard and the monitor add needs
  a camera or a light sensor, so say that it is missing from numbers measured in software.
- [x] Sunshine 2026.914.233613 (official container image, `capture=x11`, `encoder=software`) with Moonlight 6.2.0, built from
  source, without a GPU, on four cores for server and viewer. At 80 Mbit/s its picture is about as good as Fae's (video
  42.6 dB, scrolling 40.1 dB). Selkies has the same quality as above. Two rounds, averages, CPU in % of a core:

  | | App | Fae in Chrome | Selkies | Sunshine, Moonlight |
  |---|---|---|---|---|
  | Video: frames per second | 60.3 | 60.2 | 60.2 | 46.7 |
  | Video: stutters per second | 0.0 | 0.0 | 0.1 | 12.1 |
  | Video: server CPU | 67 | 82 | 80 | 150 |
  | Video: viewer CPU | 24 | 61 | 43 | 132 |
  | Video: server memory, MB | 246 | 244 | 351 | 376 |
  | Video: viewer memory, MB | 256 | 516 | 571 | 238 |
  | Scrolling: frames per second | 36.1 | 38.4 | 31.7 | 18.3 |
  | Scrolling: server CPU | 57 | 58 | 102 | 157 |
  | Scrolling: viewer CPU | 20 | 37 | 26 | 121 |
  | Scrolling: server memory, MB | 245 | 243 | 427 | 447 |
  | Scrolling: viewer memory, MB | 255 | 504 | 564 | 239 |

  Counted on both sides while scrolling, three times 5 seconds: the desktop draws 33.3 frames per second and the app shows 33.1. With
  Selkies it draws 27.5 and shows 27.7. So neither loses frames, and the rest is up to LibreOffice, GNOME and the X server.

  One more round, with KasmVNC 1.5.0 and TigerVNC 1.13.1 too, at their normal settings (video 41.6 and 44.6 dB, 47 and 102 Mbit/s).
  CPU is server and viewer in % of a core, memory is server and viewer in MB, during the video:

  | | App | Fae in Chrome | Selkies | KasmVNC | TigerVNC | Sunshine, Moonlight |
  |---|---|---|---|---|---|---|
  | Video: frames per second | 60.3 | 60.2 | 60.3 | 54.4 | 54.6 | 41.3 |
  | Video: CPU | 69 + 25 | 72 + 52 | 82 + 43 | 143 + 78 | 83 + 53 | 153 + 125 |
  | Scrolling: frames per second | 37.3 | 36.7 | 31.7 | 21.3 | 33.5 | 18.3 |
  | Scrolling: CPU | 58 + 20 | 58 + 37 | 99 + 26 | 107 + 57 | 71 + 22 | 159 + 119 |
  | Memory | 182, 254 | 181, 521 | 296, 586 | 121, 760 | 95, 23 | 316, 237 |

  Where the server's CPU goes with the video, in % of a core: Xwayland 30, x264 about 36, reading and comparing the picture about 12.
  The viewer makes no difference: the encoder takes 49 with the app and 47 with Chrome.
  - Xwayland copies every picture four times. All of it is inside the X server.
  - Tried for reading and comparing: other loops, one pass for both, and a checksum for each block instead of the old picture. All need
    about 1.4 ms, because the memory is the limit. The page's comparison saves 0.05 ms at best. Not used.

  In Chrome, the goal of being 20% better than Selkies counts only what comes on top of Chrome itself, for CPU and memory.
  What Chrome itself takes without a GPU, which limits how far Fae can get there:
  - With an empty page, 422 MB. Fae adds about 95 MB to that, and Selkies about 150. A fifth less than Selkies in total would leave 35 MB
    for Fae.
  - Showing a canvas of 1920x1080 sixty times a second takes 10% of a core for the thread that draws, even if only 64 rows change,
    because Chrome copies all of it. It is the same in a worker, on the page and with or without `desynchronized`.
    Putting it on the screen takes 11% more, and decoding 15 to 20%. Selkies has those two as well.
  - Tried: letting Chrome draw the decoded picture (`drawImage`, `createImageBitmap`). The thread then takes 23 to 64%, and
    27.5% with Fae's own drawing. Not used.
  - Tried: one video element that gets finished pictures. Handing over a mostly unchanged 1080p picture 60 times a second takes
    17 to 18% of a core in all of Chrome with a canvas, 35% with a video element in RGB, and 27 to 29% in YUV. So the canvas stays.
  - Fae's own part, comparing and converting in WebAssembly, takes 0.65 ms for each picture of the film, about 4% of a core.

  Not tested: key delay, because Sunshine can't pass on keys here without `/dev/uinput`. Both are made for computers with a GPU.
  - The player caused the lost frames and stutters of the earlier video numbers above. Its usual output (SDL) draws with Mesa and takes
    two cores. `--vo=x11 --video-sync=audio` draws 60 frames per second with every product. It uses shared memory only if the display's
    number is below 10, so the test gives each display a low number as well. Without that, Fae's and Sunshine's desktops got each
    picture in 32 strips, and GNOME drew it again.
- [ ] When all tests with the GPU are done, the same tests with the same five products on the CPU only. Before they start, check
  the settings that each project recommends for computers without a GPU.
- [ ] After that, the same tests with Sunshine on a GPU, with its key delay, its fork Apollo
  and RustDesk.
- [ ] Poor connections: pictures never stand still, text stays readable while it moves, and a good connection looks exactly as
  before. Two things can give way, the quality of each picture and how many there are, and they are decided together. 60 pictures
  that nobody can read are worse than 30 that are clear.
  - [x] How much may be on its way (`fae-network/src/carrying.rs`). The BBR of `quinn` keeps the shortest round trip for good. When
    the way got longer in a session, only 6 to 18 kB were on it at a time.
  - [x] The format is chosen when someone connects, after a short check of their connection with the first pictures, and it is
    H.264 if in doubt. It stays, and is looked at again only when someone else joins or when the person changes a setting for it.
    If AV1 takes too long, there are fewer pictures, and nobody is moved to H.264.
  - [ ] The estimate of the speed: a delay that varies is no slow connection, a long wait never becomes the usual one, it
    recovers within 1 to 2 seconds, and it goes below 1 Mbit/s.
    - Done, and measured in single runs of the comparison's page of text in Chrome, scrolled about three screens a second, on 31
      December: 49 to 60 pictures per second with 40 ms, 1% loss, uneven delay and a drop to 5 Mbit/s, with one run of 38, and 30 with
      AV1 at 5 Mbit/s. The good connection still has 60, with as much data as before.
    - Done: a good connection that drops to 1 Mbit/s no longer stands still for seconds. In six runs of the same test, in the app and in
      Chrome, the longest gaps were 0.3 to 0.8 seconds, with 6 to 9 pictures per second. They had been up to 8 seconds. The first large
      picture for a while has to arrive before others are sent, H.264's pictures wait when too much was sent, and how long pictures
      take shows how much the connection carries at least.
    - The stress test in the same build, one run each: 33 seconds of 120 without movement in the app, and 40 in Chrome, after 49 and 51
      before. The longest gaps are 5.5 and 4.2 seconds, after 8.0 and 11.7. The average in Chrome fell from 29 to 21 pictures per second.
    - Left: H.264's text that moves is smeared at 1 Mbit/s, and in some pictures at 5. The simulation in `rate.rs` is simpler than real
      connections, and only good for comparing changes.
  - Learned: fewer pictures don't always save data. AV1 finds text that has moved a little, and needs 1 to 5 kB for it. After a gap it
    has moved too far, and a picture takes 30 kB. At the same 5 Mbit/s, AV1's text can be read while it scrolls. H.264's could in some
    runs only.
  - [x] Quality and pictures per second together (`rate.rs`). The client says when each picture was there, and the desktop sets one target in
    bits per second from that. Each picture gets its part of it. First the quality falls, and when a picture would get too coarse, there are
    fewer as well, and both lose the same share. Video aims at 10 Mbit/s at 1080p and 15 at 4K, and may take 14 and 35 for a moment. Still
    pictures don't count. 28 simulated connections check it (`rate/cases.rs`).
  - [x] On slow connections, H.264 shows more than AV1. Single runs in the app at 1080p with 40 ms: a film has 59 to 60 pictures per second
    at 2 Mbit/s with H.264 and 32 to 35 with AV1, and a page that scrolls fast 10 to 17 and 3. AV1's text is clearer while it moves. So
    AV1 is only used with "Use less data".
  - [x] After a silence, `quinn` waits twice as long each time before it sends again. Fae tries again every 200 ms.
  - [x] Packets that were only late were sent a second time. At 2 Mbit/s, that took up to a third of the data.
  - [x] A delay that varies, a way that gets longer, a second drop right after the first, and a connection that gets faster while pictures
    are large: each was taken for something else, and has its own simulated connection now.
  - Measured on 1 January in the app, 1080p, one run each, with 40 ms. At 2 Mbit/s: a film 59 to 60 pictures per second, a document 20 to 36, a
    page that scrolls fast 11 to 17 with a pause of 0.6 s, and keys within 65 to 68 ms. From 20 to 2 Mbit/s, the longest pause is 0.5 s. Back
    at 11, everything has 52 to 61 again.
  - [x] Keys took 7 ms longer than before, 17.7 instead of 10.7 ms for nine out of ten, without any delay on the way. A connection with little
    to do looked slow, and each picture waited until the details of its color were encoded. Now one quick picture shows that a connection is
    fast, the details follow after the picture, and small changes count by their real size. Keys: 10.4 to 11.0 ms, in three sessions of 60.
    With 40 ms, one run each: 51 ms at 20 Mbit/s and 60 at 2. The rest of the three tests is about as before. Scrolling text is still smeared at
    2 Mbit/s, and a chaotic connection still freezes for 11 to 14 of 60 seconds.
  - [x] Pictures stopped for up to 3.5 of 5 seconds when the way suddenly got far longer, such as from 1 to 300 ms. QUIC let hardly anything
    through then, Fae took the longer way for a queue, and after its own pause it sent one large picture, which filled slow connections.
    Now a video may go on with what it needed lately, if the delay leaps from one packet to the next. If the delay grows bit by bit, the
    connection got slower, and it may not. Up to three small pictures show whether the way is longer.
    - In "chaos", one run each, a film stands still for 4.8 of 60 seconds, after 11.1 before, and a document for 10.4, after 14.2. A page that
      scrolls fast stands still for 15.6, and 13 to 25 in seven older runs, so it isn't better for sure. The first 5 seconds are: 0.3 to 0.5
      seconds for each of them, after 1.4 to 3.6. Keys without any delay: 10.8 ms for nine out of ten, as before.
    - From 20 to 2, 11 and 20 Mbit/s, nothing stands still any more, after 0.3 to 1.4 seconds. This is one run each as well.
  - [ ] "chaos" still stands still at 0.5 and 1 Mbit/s: a page that scrolls fast needs more for five pictures per second. Not measured with
    this version: Fae in a browser, without a GPU, and several people on real networks.
  - [x] After a silence, a connection sometimes needed 1 to 3 seconds more until it went on. `quinn` sends some packets without telling
    `carrying.rs`, so what was allowed after a silence didn't fit, and each new try failed in the same way. Now each one allows more. After
    3.3 seconds of silence with 2% lost, 5 of 48 runs took more than 0.6 seconds to go on, and now none of 48. Only measured in that test,
    not in a session. Keys still take 10.8 ms for nine out of ten.
  - [x] A film on a fast connection stood still for up to 0.15 seconds every few seconds, since the video has its target of 10 Mbit/s. When only
    a small part of it moved, its original pixels were sent, up to 176 kB at once, and the next pictures had to wait for that. Now they have
    to fit into what the next picture may take. At 1080p without any delay: 60.2 pictures per second with at most 25 ms between two, after 57.2
    to 59.6 and 61 to 151 ms. Keys: 10.3 ms for nine out of ten.
  - [x] When the way got up to 50 ms longer while hardly anything moved, that seemed to be a queue on a connection that carries only 0.4 Mbit/s,
    and each correction took what was sent for what fits. Now a picture that is late shows a longer way if the next ones take as long as it,
    also with a large one in between, and getting less is taken back if the way was only longer. Once a connection got slow, what it carried
    before doesn't count any more: 223 kB were sent at once at 1 Mbit/s. A film without a GPU, in frames per second (single runs, except
    three each at 1 Mbit/s):

    | | Before | Now |
    |---|---|---|
    | App, 1 Mbit/s | 30 to 32 | 42 to 43 |
    | App, 100 Mbit/s | 19 to 27 | 58 |
    | App, 250 ms | 23 to 44 | 60 |
    | App, 1% loss, 150 ms and uneven delay | 13 | 56 |
    | Chrome, 10 Mbit/s | 22 to 25 | 56 |

    With a GPU, a film in the app uses 9.7 Mbit/s with 40 ms and 20 Mbit/s, after 5.4. The comparison in the documentation has the numbers
    from before this.
  - [x] NVENC uses its preset P3 and not P4. A 4K picture takes 9.0 ms instead of 10.9, and one in 1080p 2.4 instead of 2.9, with the same
    quality and size for a film, and the same or a bit better for text that scrolls. With a GPU, a 4K film has 56 frames per second in the app
    instead of 46, and 58 in Chrome instead of 45. Nine out of ten keys take 25.8 ms at 4K instead of 27.9, and 9.8 to 10.0 at 1080p instead
    of 10.6. P2 takes only 6.6 ms at 4K, but makes scrolled text larger, which then had 43 to 56 frames per second instead of 58.
    - [x] Loading a 4K picture takes 5.6 ms more before that. On a GPU, the next one is now drawn while the last one is encoded, since the
      encoder has its own copy. A 4K film has 59.9 frames per second in the app instead of 52.9, and 58.2 in Chrome. Nine out of ten keys
      still take 25.7 ms at 4K and 10.3 at 1080p. On the CPU it stays as it was, because a picture that waits there gets old. Not tested
      on AMD and Intel GPUs.
    - [x] The probe counted too many frames at 4K, for every product: just before a new picture, the test screen can show the one before the
      last again for 2 to 5 ms. It doesn't count those any more. The numbers for 4K films above this line and in the documentation are up
      to 6 frames per second too high because of that. Whether a real monitor shows it too is unknown.
    - [x] Scrolling at 4K has 52 to 60 frames per second in Chrome instead of 43, and 60 in the app.
  - [x] Scrolling on slow connections is smoother. Fae left out pictures to save data, but the page has moved twice as far in the next one,
    which then takes twice as much. That looked like a reason to leave out even more. Now it only leaves out what doesn't fit even at the worst quality. Fae also
    forgot what a slow connection carries: it took its own queue for a longer way, and calculated the way with the speed from before the
    connection got slow. If a queue doesn't get shorter after a cut, much less is sent for a moment, which shows whose it is. With a GPU,
    a page in Chrome, in frames per second (one to three runs of each):

    | | Before | Now | Selkies |
    |---|---|---|---|
    | 1 Mbit/s | 8 to 9 | 9 to 10 | 10 |
    | 2 Mbit/s | 18 | 35 to 37 | 34 |
    | 5 Mbit/s | 33 | 57 to 60 | 60 |

    At 5 Mbit/s, the text can be read while it moves, and at 2 it is as smeared as with Selkies. A film has 57 to 59 frames per second at
    1 and 2 Mbit/s instead of 51 to 53, with the same quality. The good connection is as before.
    - [ ] At 1 and 2 Mbit/s, the page still stands still now and then, for about half a second in ten.
  - [x] "Video bitrate" and "Highest video bitrate" are settings in the app and on the page, and `highest-bitrate` in `/etc/fae/video.toml` is
    the most for everyone. Someone who wants less than the others gets a video of their own, as with the speed limit. With 5 Mbit/s chosen in
    the app, a film took 3.9 to 4.0. Not tried in a real session: the setting on the page, and the administrator's limit. People don't see in the
    settings that there is one.
  - [ ] A setting "Video format" beside "Use less data": Automatic, H.264 or AV1, for each person and connection. It decides only the
    format. Choices that aren't possible are gray and say why, and an administrator can turn AV1 off.
  - [ ] The comparison measures how readable scrolling text is, and connects over links that are slow from the start.
  - [ ] A stress test for every product ("chaos" in `scripts/compare/link.sh`): bandwidth, delay, losses and gaps change all at once
    every few seconds for two minutes, the same way for each. It counts the longest gap, how long the picture stood still, how long
    keys take, and whether the connection survives. Later, what is on the screen changes as well, and people join and leave.
- [ ] When all of the comparison is done: a stress test of 12 hours, only with Fae's app. The connection changes as in "chaos", with calm hours in between, and
  what is on the screen changes: typing, scrolling, film, switching windows, and nothing at all. People join and leave. Each minute,
  it notes the memory of the server, the viewer and the GPU, the CPU, open files and the size of the logs. Every half hour, the typing
  and film tests run on a good connection. At the end, both have to be as good as at the start, nothing may have grown all the
  time, and the desktop must never have ended.
- [ ] Later: H.265, which needs less data than H.264, on GPUs that have it and in viewers that can
  decode it. Look at what its patents mean for Fae first.
- [ ] Errors on the page of browsers have a better place and plainer words than the line for
  "Connecting…". Needs a picture first.
- [x] Recordings can be exported as MP4, a whole one or the part that someone chooses, with its sound, in the app and in browsers. The
  file isn't encrypted, and the person hears that before. It follows the policies for taking files out of the desktop.
  - Done: the server makes the video (`desktop/exporting.rs`), and the app and browsers save it like any download, with
    progress, pause and cancel. After a lost connection it goes on, because the server keeps the last video for 10 minutes.
  - The video has the desktop, drawings, pointers with names, and the sound of the desktop and of calls. It has at most 60
    pictures each second, and one size. The MP4 file and its AAC sound come from crates in Rust, the video from x264.
  - 19 seconds of 1080p with a playing video took 5 seconds on 4 cores, and became 14 MB. 13 seconds at 1280x800 took 1 to
    1.4 seconds, and became 2 to 3 MB. One hour of constant movement at 1080p would take about 16 minutes.
  - **Export** is on the play bar, for the chosen part or all of it, and in the list of recordings when one is pointed at.
  - Untested: the last step in the app, where the system asks where to save, touch screens, macOS, Windows, recordings from
    GPU encoders, Safari and Firefox.
- [ ] Audits of the features and the ease of use of these, compared with Fae.

## Open questions
1. Which AMD and Intel machines are available for Phase 11?
2. Should RHEL 8 be a compatibility check rather than the first target?
   Recommended: yes, because Google's Chrome requirements don't list RHEL.
3. Which X11 desktop should the Phase 2 test use? Recommended: Xfce.
4. Can one user have several desktops at once? Recommended: one by default.
5. Can people without a Fae account join as guests using only the desktop
   password? Recommended: no by default, with an administrator setting to allow
   it.
6. Must Safari and Firefox pass the 4:4:4 test, or only Chrome and Edge?
   Recommended: require it in all four, unless testing shows one can't do it.

## How to work with me
- Create the repo right away, as described above. After that, don't write
  feature code until I say so.
- When reviewing this plan, tell me what's wrong, risky or missing, and ask me
  about anything that would change the design.
- When you change a document or prompt, give me the full updated version, not
  a list of edits.
- Look up current documentation for APIs, drivers and libraries instead of
  relying on memory.
- Say plainly when something is untested. Don't claim hardware support that
  hasn't been run on that hardware.
