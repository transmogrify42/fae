# Fae

GPU-native virtual desktops. Use GPU-accelerated Linux, Windows and macOS desktops from anywhere. Run them on your own machine or in
the cloud, connect with the app or a browser, and invite others to work with you. Fae is an open-source alternative to Amazon DCV,
written in Rust.

- **Linux, Windows and macOS.** Create as many virtual desktops as you need on a Linux machine, or connect to the desktop that's
  already open on a Linux, Windows or macOS computer.
- **GPU-native.** Virtual desktops share the GPU for both graphics and video. If you don't have one, Fae works without it.
- **Always on.** Virtual desktops don't need a monitor, and they keep running when you disconnect.
- **Collaboration.** Send someone a link and they can join from a browser to point, draw, chat, call or take over the mouse.
- **Sharp text.** Fae uses full color resolution, and a still picture matches the original exactly.
- **Built for organizations.** Single sign-on, policies, an audit log, recordings, and many servers behind one address.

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
