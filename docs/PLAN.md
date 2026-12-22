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
- Two clients on different machines work in the same session. Either can type
  and click without first asking for control.
- Each person can see who else is connected and where their pointer is.
- One client joining, leaving or having a slow connection doesn't interrupt
  or slow down the other.
- The session owner decides who can join and whether they can control or only
  view, and can remove someone at any time.

Design questions to answer:
- Input: one shared cursor, or a real cursor per person? X11 and Wayland may
  allow more than one. Windows and macOS probably don't.
- Video: clients may need different resolutions, formats and bitrates. Decide
  when to share one encoded stream and when to encode separately.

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

## Suggested architecture (challenge this if you see a better way)
- A small privileged service handles login and starts sessions. A separate
  unprivileged process per session handles capture and encoding, and accepts
  several clients.
- Authentication is a pluggable part of the login service, with local (PAM)
  login and OpenID Connect as the first two options.
- One backend interface for every OS: create display, resize, get frame,
  send input. Input events carry which client they came from.
- Linux X11: a virtual X server per session. Compare two ways to give apps the
  GPU: direct access through DRI3, or VirtualGL's EGL back end. Prefer
  whichever runs Chrome without a wrapper on all three vendors.
- Linux Wayland: our own headless compositor that accepts GPU buffers
  (DMA-BUF), with Xwayland for older apps.
- Windows: virtual display driver plus Desktop Duplication.
- macOS: ScreenCaptureKit plus VideoToolbox.
- Desktop client: Rust, for Windows, macOS and Linux, with hardware decoding.
  It carries what browsers can't, such as full USB and smart card redirection,
  system keyboard shortcuts and better multi-monitor support.
- Browser client: WebCodecs decoding in a worker, drawn with WebGPU or WebGL.
- Both clients share `fae-protocol`. Use QUIC for the desktop client and
  WebTransport for the browser, each with a TCP-based fallback.

## Risks to check early
- AMD GPUs may have no native 4:4:4 encoding, and support on NVIDIA and Intel
  varies by GPU generation and format. Check current vendor documentation and
  have `fae probe` report it.
- Hardware 4:4:4 decoding varies by client GPU, OS and browser. Test it.
- The two-stream 4:4:4 method uses extra encoder capacity, and both halves of
  a frame must be shown together. Measure the cost and check for artifacts.
- Chrome may fall back to software rendering in a virtual X session, or have
  trouble with its GPU sandbox. Test this before settling the X11 design.
- RHEL may not ship the Mesa VA-API drivers AMD needs for video encoding.
  Confirm this on RHEL 8.
- Each GPU can only encode so many streams at once, and NVIDIA consumer cards
  have a driver-enforced session cap. Two-stream 4:4:4 and several clients per
  session both use this up faster. `fae probe` should report the limit where
  it can, and Fae should fall back to another encoder when it's reached.
- One heavy user can slow down everyone else on a shared GPU. Find out what
  per-session limits each vendor's driver supports.
- With SSO, the OS never receives the user's password. That can leave desktop
  keyrings locked and break network home folders that need a Kerberos ticket.
  Find out how to handle this on each host OS.
- VirtualGL's EGL back end doesn't support every OpenGL feature.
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
2. One virtual X11 session on RHEL 8 where Chrome passes the GPU test above
   for a single user. Do this on all three vendors before building the
   streaming.
3. Stream that session with keyboard and mouse to a minimal desktop client,
   with local login and TLS. Start with 4:2:0 H.264 to prove the pipeline,
   then pass the 4:4:4 test on all three vendors. Design the protocol for
   4:4:4 and several clients per session from the start. Measure
   input-to-screen latency from the start too.
4. Multi-user: two people on separate desktops sharing one GPU, then two
   people working in the same desktop. Sessions survive a disconnect. This
   must pass on NVIDIA, AMD and Intel before moving on.
5. The browser client, including the 4:4:4 and multi-user tests.
6. SSO with OpenID Connect, passing the SSO test in both clients.
7. Wayland, more encoders, audio, clipboard, files and multiple monitors.
8. Session management API, SAML and Kerberos, recording, device redirection.
9. Windows hosts, then macOS hosts.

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
