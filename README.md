# Fae

Fae is an open-source, GPU-accelerated virtual desktop system written in Rust.
It aims to be an alternative to Amazon DCV (formerly NICE DCV): full desktops
that run on a server, use its GPU, and are reached from a desktop client or a
browser.

**Fae is at an early stage and is not usable yet.** This repository currently
holds the plan and the first tool, `fae probe`. Everything below is a goal, not a
working feature.

## Goals

- Easy to install and use: one package, one command, and good defaults.
- Real virtual desktops that need no monitor and keep running after you
  disconnect, not just screen streaming.
- Real GPU acceleration for the apps inside a session, including Chrome.
- Equal support for NVIDIA, AMD and Intel GPUs, with one GPU shared between
  several sessions.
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

With a current stable [Rust toolchain](https://rustup.rs):

```sh
cargo build
cargo run -p fae-cli -- probe
```

For now, the only working command is `fae probe`, which reports what this
machine's GPUs claim they can render and encode. Add `--json` for machine-readable
output. The Linux side has not been run on real GPUs yet.

## License

Fae is licensed under [GPL-3.0-or-later](LICENSE), except for `fae-protocol`,
which is licensed under [Apache-2.0](crates/fae-protocol/LICENSE) so that anyone
can build a compatible client.
