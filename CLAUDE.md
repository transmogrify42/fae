# Fae

An open-source GPU virtual desktop in Rust. `docs/PLAN.md` has the goals, the phases and what
is done, tested and left. Read the current phase there first.

## Code
- Follow SOLID, KISS and DRY. Where they pull apart, prefer the simpler code: no interface or
  abstraction before something needs it.
- Be wary of special cases. Fae doesn't care what runs inside a desktop, and doesn't change
  people's own files.
- Every screen is designed with care, and nothing is on it that doesn't earn its place. Native
  clients follow the conventions of their system.
- Comments and messages use short, plain sentences. Comments say why. No emoji.
- Prefer crates written in Rust to C and C++. Look for one before adding anything else, and measure
  it.
- Other projects may inspire, but never copy their code.

## Layout
- `crates/fae-protocol`: messages, links and passwords. Anything may depend on it.
- `crates/fae-network`: reaching a computer that runs Fae, for clients and gateways.
- `crates/fae-server`: the desktop: compositor, encoding and connections.
- `crates/fae-client`: the native client for Linux, macOS and Windows.
- `crates/fae-web`: the page for browsers, in TypeScript, and what serves it.
- `crates/fae-cli`: the `fae` command.
- `crates/fae-clipboard`: the clipboard of the computer, for the client and for Windows and macOS hosts.
- `crates/fae-clippings`: the clipboard history: what is in it, how it is encrypted, and how it is kept.
- `crates/fae-reading`: reading the text on the screen, so that recordings can be searched.
- `crates/fae-sound`: encoding, resampling and playing sound.
- `crates/fae-load`: how busy a computer and its GPUs are, for the server and the client.
- `crates/fae-kerberos`: Kerberos tickets.
- `crates/fae-x264` and `crates/fae-nvenc`: encoders on the CPU and on NVIDIA GPUs.
- `crates/fae-aom`: AV1 on the CPU, for slow connections.
- `crates/fae-strips`: the original pixels of what is still, packed with Zstandard.
- `crates/fae-canvas`: what the page needs to draw without a GPU, as WebAssembly. `npm run canvas` builds it.
- `crates/fae-va`: encoding on AMD and Intel GPUs, with Vulkan or VA-API.
- `crates/fae-devices`: cameras and gamepads for programs in the desktop, without root.
- `crates/fae-udev`: the part of libudev that finding gamepads needs, loaded only if it is there.
- `crates/fae-vaapi`: video decoding for Chrome on NVIDIA GPUs.
- `crates/fae-xwayland`: what is missing between Xwayland, GNOME and NVIDIA GPUs.

## Build and test
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets` and
  `cargo test --workspace` pass before every commit.
- The page: `npm test` and `npm run build` in `crates/fae-web/page`. Commit `crates/fae-web/built`.
- The protocol: edit `crates/fae-protocol/schema/messages.capnp`, only adding to the end. Then,
  with `capnp` 1.6.1, run `UPDATE=1 cargo test -p fae-protocol --test generated` and the same with
  `--test documented`, and `npm run schema` and `npm run build` in the page's folder.
- `scripts/test-rocky8.sh` checks Rocky Linux 8, the oldest supported system.
- `scripts/test-cluster.sh` runs a gateway and ten servers on this computer, and breaks them.
- `scripts/benchmark.sh` measures. Benchmark and profile new work, and write the numbers down.
- Tests that need a GPU wait in `docs/GPU-TESTS.md`, and `scripts/test-gpu.sh` runs them together.
- Test what matters, without going overboard.

## Working rules
- Each phase has its own branch, such as `phase-6`, and one pull request into `main`. Commit
  and push finished work there often, never to `main`. When a phase is done and tested, merge its
  pull request and start the next one without asking.
- Commit messages have no `Co-Authored-By` and no session links.
- Make ordinary decisions, report them, and keep going. Ask before using EC2, and stop
  machines as soon as they aren't needed.
- Never change a database without permission.
- Don't reorder the plan's phases unless asked. CI stays off for now.
- Say plainly what is untested, and what doesn't work.
- Never commit keys, account details or the names of machines.
