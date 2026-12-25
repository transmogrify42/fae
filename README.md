# Fae

Fae is an open-source virtual desktop. It creates complete desktops with GPU acceleration, on your own computer or in the
cloud. Open them from anywhere, in the app or a browser, and work in them alone or with others. It is written in Rust, and aims to
be an alternative to Amazon DCV.

- **Virtual desktops.** Each one is a complete Linux desktop. It needs no monitor, and keeps running after you disconnect. Start as
  many as you like on one computer.
- **Fast.** They share the computer's GPU, which draws the picture and encodes the video. Without a GPU, the CPU does both well.
- **Made for working together.** Invite people with a link. They need only a browser. Point, draw, chat and call.
- **The desktop you already have.** Fae also opens the one on a computer's own screen, on Linux, Windows and macOS.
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
