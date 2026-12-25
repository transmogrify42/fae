# Fae

Fae runs full desktops on a server and shows them in an app or a browser. It is open source, written in Rust, and
aims to be an alternative to Amazon DCV.

- **Fast.** The server's GPU draws the picture and encodes the video. Without a GPU, the CPU does both well.
- **Always there.** Desktops need no monitor, and keep running after you disconnect.
- **Made for working together.** Several people can use one desktop, point, draw, chat and call.
- **Sharp.** Text has full color, and still pictures are exact.
- **Ready for organizations.** Single sign-on, policies, an audit log, recordings, and many servers behind one address.

Fae runs desktops on Linux, and shares the open desktop of Linux, Windows and macOS computers. The app runs on all three.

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
