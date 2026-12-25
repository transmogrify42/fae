# Fae

**Work together on any computer, from anywhere.** Fae opens the desktop of another computer in a window on yours. Everyone
you invite sees the same screen, and can work in it with you. It is open source, written in Rust, and aims to be an
alternative to Amazon DCV.

- **Any computer.** Use the Linux, Windows or macOS computer that you already have, from the app or a browser.
- **Made for working together.** Invite people with a link. They need only a browser. Point, draw, chat and call.
- **New desktops too.** On Linux, start as many as you like. They need no monitor, and keep running after you disconnect.
- **Fast.** The computer's GPU draws the picture and encodes the video. Without a GPU, the CPU does both well.
- **Sharp.** Text has full color, and still pictures are exact.
- **Ready for organizations.** Single sign-on, policies, an audit log, recordings, and many servers behind one address.

## Start

[Install Fae](https://transmogrify42.github.io/fae/start/install/), and then:

```sh
fae start --name work
fae connect work                 # on the same computer
fae connect zoe@server:work      # from another one, over SSH
fae url work --browser           # a link for a browser
```

The [documentation](https://transmogrify42.github.io/fae/) explains everything else.

## State

Fae hasn't had a release yet. It is tested on Linux, mostly without a GPU and on one NVIDIA GPU. The documentation says
[what works where](https://transmogrify42.github.io/fae/reference/what-works/), and [docs/PLAN.md](docs/PLAN.md) what is
done, measured and left.

## Build it

[Build from source](docs/site/src/content/docs/develop/building.md) has the steps. The other pages about development are next to it.

## License

Fae is licensed under [Apache-2.0](LICENSE).
