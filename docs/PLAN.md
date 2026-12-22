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
- `LICENSE`: the full GPL-3.0 text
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
- License: GPL-3.0-or-later, except `fae-protocol`, which is Apache 2.0 so
  anyone can build a compatible client.
- Written from scratch. Selkies can inspire the design, but don't copy its code.
- Real virtual desktops, not just screen streaming: that is what I find
  missing in Selkies.
- Hosts: Linux on Wayland, Linux on X11 (including RHEL 8), macOS, Windows.
- GPUs: NVIDIA, AMD and Intel, with equal support. Sharing one GPU between
  several virtual sessions is required on all three. A feature isn't done
  until it works on all three.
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

## Ease of use (proposed)
- One package and one command to get a working server.
- Good defaults: Fae detects the GPU and picks the encoder by itself. Every
  choice can be overridden.
- SSO is optional to set up. A single-person install works with a normal
  local login.
- Clear errors that say what is missing and how to fix it.

## GPU acceleration inside the session (proposed acceptance test)
In a virtual session with no monitor attached, on NVIDIA, AMD and Intel:
- chrome://gpu shows hardware acceleration for compositing, rasterization
  and WebGL.
- The WebGL renderer is the real GPU, not SwiftShader or llvmpipe.
- It works from the normal Chrome launcher, with no special flags or wrapper.
- Chrome's sandbox stays on.
- Two users can do this at once on one GPU.
Stretch goals: WebGPU, and hardware video decoding inside Chrome.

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
- When a desktop password is set, nobody but the owner can join without it.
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
  permissions, all off for view-only people by default.
- The owner is warned that anyone with control
  acts as the owner, with the owner's files and logins.

Who the owner is:
- A desktop belongs to the OS account it was started under. The login service
  records this when it creates the session, and only it can change it.
- The server decides who is the owner from the sign-in, never from what the
  client claims. It compares the account's user ID, not its display name.
- The owner goes straight to their desktop with no desktop password. Everyone
  else needs an invitation or the password. Knowing the password never makes
  someone the owner.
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
  Okta, Microsoft Entra ID and Google. Then SAML, and Kerberos or Active
  Directory.
- Use the provider's own login page, including its multi-factor login. Fae
  never sees the user's SSO password.
- The desktop client signs in through the system browser.
- Map each SSO identity to a local user account, with groups deciding who can
  log in, who can administer and who can join shared sessions.
- Use well-reviewed libraries for authentication. Don't write our own crypto
  or token validation.

Proposed acceptance test: a user signs in through a test identity provider,
such as Keycloak, from both clients and lands in their own desktop, running as
the right OS user, without typing a second password. Removing their access at
the provider stops new logins.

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
- Adaptive streaming over QUIC, with a TCP fallback
- Audio in and out, webcam, clipboard, file transfer, printing
- Keyboard, mouse, touch, stylus, gamepad
- USB, smart card and WebAuthn redirection
- Shared sessions with per-user permissions
- TLS encryption and pluggable authentication

## Ideas for going further (proposed)
- Sharpening to fully lossless when the screen is still
- Some device support in the browser client, through WebUSB and WebHID
- Session recording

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
- Test every build step on simulated links as well as a LAN: added delay, packet
  loss, limited bandwidth and a mid-session change. Set number targets for
  input-to-screen latency on each before step 3.

Open: how people reach a server behind NAT or a firewall (direct port, VPN or a
Fae gateway).

## Architecture
- A small privileged service handles login and starts sessions. A separate
  unprivileged process per session handles capture and accepts several clients.
- Encoding runs in its own process, so a driver crash doesn't end the desktop.
- Authentication is a pluggable part of the login service, with local (PAM)
  login and OpenID Connect as the first two options.
- Session creation, capture and input are separate interfaces. Each OS backend
  reports what it supports, because Windows and macOS mostly attach to an
  existing desktop. Input events carry which client they came from.
- Linux: one headless compositor of our own that accepts GPU buffers (DMA-BUF).
  X11 desktops run inside it through full-screen Xwayland. This gives one capture
  path and avoids relying on DRI3 in a virtual X server, which KasmVNC's
  documentation says NVIDIA's closed driver lacks. This is unproven until step 2
  passes on all three vendors. The fallback is headless Xorg.
- GNOME and KDE on Wayland are compositors themselves, so they need a separate
  backend that captures through PipeWire and sends input through their own
  interfaces. This comes after X11 desktops work.
- Windows: virtual display driver plus Desktop Duplication.
- macOS: ScreenCaptureKit plus VideoToolbox.
- Desktop client: Rust, for Windows, macOS and Linux, with hardware decoding.
  It carries what browsers can't, such as full USB and smart card redirection,
  system keyboard shortcuts and better multi-monitor support.
- Browser client: WebCodecs decoding in a worker, drawn with WebGPU or WebGL.
- Both clients share `fae-protocol`. Use QUIC for the desktop client and
  WebTransport for the browser, each with a TCP-based fallback.
- Two-stream 4:4:4 is a core part of the protocol. Both halves of a frame carry
  the same frame ID and are shown together.

## Risks to check early
- AMD's AMF documentation lists only 4:2:0 encoding. NVIDIA documents H.264 and
  H.265 4:4:4 encoding on Pascal and later, and Intel documents H.265 4:4:4 on
  Ice Lake and later. None of this has been tested. `fae probe` should report it.
- Hardware 4:4:4 decoding varies by client GPU, OS and browser. Test it.
- The two-stream 4:4:4 method uses extra encoder capacity, and both halves of
  a frame must be shown together. Measure the cost and check for artifacts.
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
- Licenses: dependencies must be compatible with GPL-3.0-or-later. Flag
  "GPL 2.0 only" and proprietary code. Never ship an FFmpeg build made with
  `--enable-nonfree`. Keep GPL and LGPL code out of `fae-protocol`. Run
  `cargo deny` in CI.
- H.264 and H.265 have patent considerations, separate from the code license.
  Raise this before we publish binaries.

## Suggested build order (after the repo exists and we've reviewed the plan)
1. `fae probe`: reports a machine's GPU rendering and encoding support,
   including 4:4:4.
2. A small throwaway test of the Linux design: our headless compositor with an
   X11 desktop in full-screen Xwayland, where Chrome passes the GPU test above
   for a single user. Do this on all three vendors before building the
   streaming. If it fails on any of them, test headless Xorg.
3. Stream that session with keyboard and mouse to a minimal desktop client,
   with local login and TLS. Start with 4:2:0 H.264 to prove the pipeline,
   then pass the 4:4:4 test on all three vendors. Design the protocol for
   4:4:4, several clients per session, per-client permissions, keyboard layouts
   and input methods from the start. Include basic text clipboard and network
   adaptation. Measure
   input-to-screen latency from the start too.
4. Multi-user: two people on separate desktops sharing one GPU, then two
   people working in the same desktop, with control and view-only access, the
   list of connected people and the desktop password. One
   client on a LAN and one on a simulated WAN must not affect each other. Sessions
   survive a disconnect. This
   must pass on NVIDIA, AMD and Intel before moving on.
5. The browser client, including the 4:4:4 and multi-user tests.
6. SSO with OpenID Connect, passing the SSO test in both clients.
7. GNOME and KDE on Wayland, more encoders, audio, full clipboard, files and
   multiple monitors.
8. Session management API, SAML and Kerberos, recording, device redirection.
9. Windows hosts, then macOS hosts.

## Open questions
1. Which NVIDIA, AMD and Intel machines are available for testing?
2. Should RHEL 8 be a compatibility check rather than the first target?
   Recommended: yes, because Google's Chrome requirements don't list RHEL.
3. Which desktops must work first? Recommended: Xfce on X11.
4. Can one user have several desktops at once? Recommended: one by default.
5. Can people without a Fae account join as guests using only the desktop
   password? Recommended: no by default, with an administrator setting to allow
   it.
6. Which browsers must pass the 4:4:4 test? Recommended: Chrome and Edge first,
   then test Safari and Firefox.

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
