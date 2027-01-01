---
title: Protocol
description: How an app or a browser talks to a virtual desktop.
---

If you want to write your own client for Fae, or find out why a connection fails, you need to know what the two sides send to each other. This page describes a connection from the first message to the last. The [list of all messages](#messages) is at the end.

In this page, a client is the Fae app or a browser, and "desktop" is short for a virtual desktop.

## Overview

A desktop and its clients exchange messages. The same messages travel over every kind of connection:

| Connection | Used by | Encryption |
| --- | --- | --- |
| QUIC | The native client, over the network | TLS 1.3 |
| WebTransport | Browsers | TLS 1.3 |
| WebSocket over HTTPS | Both, where a network blocks UDP | TLS 1.3 |
| SSH | `fae` with a computer that accepts SSH | SSH |
| Unix socket | Programs on the desktop's own computer | None. File permissions protect it |

A desktop listens on port 8000 plus its display number, so desktop `:32` uses 8032. QUIC and WebTransport use the
UDP port, and HTTPS uses the TCP port with the same number. A shared server listens on 443.

The messages are defined in
[`messages.capnp`](https://github.com/transmogrify42/fae/blob/main/crates/fae-protocol/schema/messages.capnp). There are two at the top: `ToServer` for everything that a client
sends, and `ToClient` for everything that it receives. Each holds exactly one of the kinds in the list.

## Message format

Every message uses the standard stream format of [Cap'n Proto](https://capnproto.org/encoding.html), in a single segment:

| Bytes | Content |
| --- | --- |
| 0 to 3 | The number of segments minus one. Always 0 |
| 4 to 7 | The length of the message in words of 8 bytes, lowest byte first |
| From 8 | The message |

A message from the desktop can have up to 64 MiB. A client may send up to 2 MiB, and up to 64 KiB before it has
been let in. The connection ends if a message is larger or damaged.

WebSocket frames and QUIC packets have no meaning of their own: one message can span several, and several can share one.

## Connecting

1. The client connects with QUIC, using the ALPN name `fae`. If there is no connection after one second, it also tries
   HTTPS, and keeps whichever works first.
2. Browsers fetch `/certificate`, which returns the SHA-256 hash of the certificate for WebTransport, and then
   connect with that hash. If that fails within three seconds, they open a WebSocket.
3. The client opens one stream in both directions, and sends `hello`.

| From | Message | When |
| --- | --- | --- |
| Client | `hello`, with the version and a secret or a password | First |
| Desktop, then client | `passwordAnswer`, then `passwordProof` | Only with a password |
| Desktop | `welcome`, with the title, the size and a token | Once the client is let in |
| Desktop | `people`, `monitors`, `mayChat`, `mayListen` and others | Right after that, and after each change |
| Desktop | `picture`, a whole one | Once |
| Client | `key`, `pointer`, `scroll` and others | Any time |
| Desktop | `picture`, `cursor`, `sound` and others | Any time |
| Client | `arrived`, with the number of a picture | After each picture |
| Desktop | `ended`, with the reason | Last |

If the desktop doesn't let the client in, it answers `refused` with a reason for people to read, and the connection ends.

### Authentication

A connection proves this in one of four ways:

- **A link**, such as `fae://server:8032/#…`. The part after `#` holds 16 secret bytes and the SHA-256 hash of the desktop's
  certificate, in URL-safe Base64. The client accepts only that certificate, so nobody can pretend to be the desktop. A link works once, within 24 hours. The client then gets a token for coming back, which lasts 24 hours after its last use, or for the owner until the desktop ends.
- **A password.** The native client uses OPAQUE ([RFC 9807](https://www.rfc-editor.org/rfc/rfc9807)): the password never leaves the client, and
  both sides mix the certificate into the exchange, so that nobody in between can use it or guess from it. The page for
  browsers sends the password itself inside TLS, because whoever could change the exchange could also change the page.
- **A token** from the last `welcome`. A client uses it to come back after a lost connection.
- **The connection itself**, over SSH or the Unix socket. The operating system already knows whose it is.

A client that connects over SSH can set `wantsDirect`. `welcome` then contains the port, the certificate and a token, and
the client moves to QUIC, which copes better with lost packets.

### Shared servers

With a shared server, `signIn` comes before `hello`. The service answers with `question` as often as it needs to, or with
`signInAt`, which is the page of an identity provider. After `signedIn`, the client chooses a desktop with
`openDesktop`, or starts one with `startDesktop`. It then sends `hello` over the same connection, and from
there on everything is as above. A gateway passes the connection on to the server with the desktop.

## Pictures

The desktop sends a picture whenever the screen changes, and nothing while it is still. A picture consists of up to three layers:

1. `data` is an H.264 video in 4:2:0, which nearly every decoder can handle.
2. `color` is a second H.264 video with the color that 4:2:0 loses, so that colored text stays sharp.
3. `strips` contain the original pixels of whatever has stopped moving, as PNG. They cover the video.

A client decodes the first video, adds the second one where `coarse` says that it is up to date, and draws the
strips over both where `exact` says so. The schema has the formulas. A client that can't keep up can ask for `data` alone with `lessData`.

With `decodesAv1`, a client says that it can decode AV1 with a color for each pixel (4:4:4). If it also asks for less data, `format` can
then be `av1`. `data` has all of the color in that case, so `color` stays empty. The strips work as before.

The client confirms each decoded picture with `arrived`, together with when it was there by the client's own clock, and how long it
waited for the decoder. From this the desktop calculates how much the connection carries, how long the way is, and whether the decoder is
slow. On a slow connection, pictures get smaller, and if that isn't enough, there are fewer of them as well. A slow decoder gets fewer
pictures at full quality.

A client that can't decode a picture sends `startOver`, and receives a whole one.

## Stuck keys

While a key, a button or a finger is down, the client repeats its message every 200 ms. The desktop lets go one second after the last
one. A lost connection therefore can't leave a key pressed.

## Channels

A channel connects a program in the desktop with one on a person's own computer. After `welcome`, a client says with `channels` for
which names it has a program. `fae channel NAME` connects to the desktop's Unix socket and sends `channel` with `open` instead of `hello`.
The desktop passes that on to the owner if they offer the name, and otherwise to the last person who connected and offers it, with a number, and the client starts its program.

Then both sides send `data`, and answer each one with `taken` once their program has read it. This is how the sender finds out
how much the connection can carry. `close` ends one direction, so a program can still answer after the end of the
question. `gone` ends both.

## Lost packets

In a stream, everything waits for whatever was lost before it. On a link with 200 ms round trip, that is
more than 200 ms for each loss. Over QUIC and WebTransport, both sides therefore use datagrams:

- **Sound** and the voices of a call always use them, once the client has shown that datagrams arrive.
  Each contains the previous one as well, so losing a single one is not audible.
- **What a microphone hears** goes to the desktop in the same way.
- **Pictures** use them after the first loss on the connection. Until then, the stream is cheaper.
- **Everything else** stays in the stream, in order.

SSH, WebSocket and Unix sockets have no datagrams, so everything stays in order there.

The first byte of a datagram says what it is. Numbers have their lowest byte first.

| First byte | From | Content |
| --- | --- | --- |
| 0 | Client | Nothing. It shows that datagrams arrive. Repeated every 500 ms, at most 10 times, until the desktop answers with one |
| 1 | Client | What has arrived, and what is missing: the number of the first part that isn't there (4 bytes), then for each row of missing parts the first one (4) and how many there are (1) |
| 2 | Desktop | A part of a picture: its number (4), the round trip in ms (2), and the part itself, which is described below |
| 3 | Desktop | Sound: its number (4), the message, and the previous message if there is room |
| 4 | Desktop | A parity: the first part that it covers (4), how many it covers (1), its index (1), the round trip in ms (2), and the data |
| 5 | Desktop | The voices of a call, like sound but with numbers of their own |
| 6 | Client | What a microphone hears, laid out like sound: `speak` or `talk` |

In WebTransport, the number of the session precedes this, as HTTP/3 requires.

A picture is cut into parts of equal size, so that each packet has at most 1150 bytes. Parts are numbered from 1 through the whole
connection. Each one starts with 10 bytes: how many pictures came over the stream before the first loss (4), how much of the
picture's message is left from this part on (4), and how much of that is in this part (2).

A parity covers up to 128 parts in a row, including those 10 bytes, and reaches back over the last four pictures. It is the sum of
the parts, each multiplied by a weight, in the field with 256 elements and the polynomial `0x11d`. The weight is the
inverse of `(128 + index) XOR (part modulo 128)`. This is a Cauchy Reed-Solomon code: any parities that cover the same
parts can replace as many of them. Because parities overlap, those of the next picture also help with what was lost in this one. Networks
often lose several packets in a row, and this is what helps then.

The desktop sends as many parities as the usual loss requires, with a wide margin, and none if less than 0.05% is lost. If something is
still missing after 15 ms, the client asks for it. The desktop then sends those parts again, and a parity for
every four of them. Clients deliver all messages in their original order.

Both sides use BBR for congestion control, because it doesn't mistake every loss for a full link.

## Versions

`version` in `hello` is 1. It changes only when older programs would misunderstand newer ones. Everything else grows:

- New messages and fields are only added at the end.
- A program ignores messages that it doesn't know, and unknown fields have their default value.
- Fields that aren't used any more stay in the schema, with a comment.

After a change to the schema, run these commands:

```sh
UPDATE=1 cargo test -p fae-protocol --test generated
UPDATE=1 cargo test -p fae-protocol --test documented
cd crates/fae-web/page && npm run schema && npm run build
```

## Performance

All numbers come from a virtual machine with 4 cores and no GPU, with H.264 from x264. The links were simulated. Nothing here was
measured on a real bad network, with a decoder that is really slow, or on a GPU since the last changes.

### Response

The middle value of each step, at 1920x1080:

| Step | Someone types | 3D fills the screen |
| --- | --- | --- |
| Draw the desktop | 1.6 ms | 1.5 ms |
| Load the picture | 1.0 ms | 4.1 ms |
| Encode it | 4.0 ms | 9.0 ms |
| From the key to the decoded picture | 11.5 ms | |

### Bad links

Moving 3D at 1280x720. A link is written as round trip, loss and speed. The gap is the one that 99% of the gaps between two pictures
don't exceed.

| Link | Native client, all in one stream | Native client, now | Browser, now |
| --- | --- | --- | --- |
| Local network | 60 pictures per second, 22 ms | 60, 21 ms | 60 |
| 80 ms, 1%, 20 Mbit/s | 60, 112 ms | 60, 24 ms | 59 |
| 200 ms, 3%, 5 Mbit/s | 51, 252 ms | 59, 26 ms | 50 to 57 |

WebRTC between two Chrome browsers on the same links, with similar pictures:

| Link | Pictures per second | Frozen | Delay that its buffer adds |
| --- | --- | --- | --- |
| 80 ms, 1%, 20 Mbit/s | 55 | 1.8% of the time | 88 ms |
| 200 ms, 3%, 5 Mbit/s | 48 | 11.5% of the time | 237 ms |

Losses in bursts, with 80 ms, 3% in groups of about four packets, and 20 Mbit/s:

| Client | Pictures per second | Gap | Frozen |
| --- | --- | --- | --- |
| Native | 60 | 68 ms | |
| Browser | 56 | | 1.9% of the time |

Two cases remain weak. If about ten packets in a row get lost, pictures are frozen for about 12% of the time in simulations. If three
people share one link with 200 ms, 3% and 5 Mbit/s, they are frozen for 60 to 70% of the time.

### Writing and reading messages

Time to write and read a message with a picture of 10 KB, and the size of a pointer's position:

| Format | Write | Read | Position |
| --- | --- | --- | --- |
| Cap'n Proto | 308 ns | 274 ns | 48 bytes |
| Protobuf (`prost`) | 204 ns | 215 ns | 12 bytes |
| FlatBuffers (`planus`) | 644 ns | 8 ns | 48 bytes |
| `postcard` | 252 ns | 14 ns | 9 bytes |

A connection carries a few hundred messages per second, so none of these differences matters. Cap'n Proto was
chosen because old and new programs understand each other, and because it exists for Rust and for TypeScript.

### Memory

A desktop with one client at 1280x720 uses 170 MB, including the Wayland compositor and the encoder. The client uses 33 MB
without its window.

## Building a client

The crate `fae-protocol` contains the messages, links and OPAQUE. `fae-network` contains the connections, including lost packets.
Both have the Apache 2.0 license. [`viewer.rs`](https://github.com/transmogrify42/fae/blob/main/crates/fae-client/examples/viewer.rs) is a small client that decodes
everything and shows nothing.

## Messages

<!-- Made from crates/fae-protocol/schema/messages.capnp by `UPDATE=1 cargo test -p fae-protocol --test documented`. Don't change it here. -->

Clients send [`ToServer`](#toserver), and desktops send [`ToClient`](#toclient). All others are parts of these two.

### ToServer

Exactly one of these at a time.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `hello` | [`Hello`](#hello) | Always first. |
| 1 | `key` | [`Key`](#key) |  |
| 2 | `pointer` | [`Point`](#point) |  |
| 3 | `button` | [`Button`](#button) | While a key or button is down, the client repeats that message several times a second. When it stops, the server lets go, so that a lost connection doesn't leave it down. |
| 4 | `scroll` | [`Scroll`](#scroll) |  |
| 5 | `received` | `UInt64` | Only from old clients, which now say `arrived`. |
| 6 | `startOver` | `Void` | The client can't decode, and needs a whole picture. |
| 7 | `resize` | [`Extent`](#extent) | Pictures show whether and when the desktop does it. |
| 8 | `passwordProof` | `Data` | OPAQUE's last message. |
| 9 | `layout` | `Text` | The keyboard's layout, whenever it changes, and once at the start if the client knows it. These are parts of XKB's symbols with a plus between them: "de(nodeadkeys)", or "us+ctrl(nocaps)". The desktop keeps its layout if it doesn't know this one. |
| 10 | `keymap` | `Text` | The same as XKB's complete text format, from a client that doesn't know the name. |
| 11 | `layoutInKeymap` | `UInt8` | Which of the layouts in that is on, from zero. |
| 12 | `lessData` | `Bool` | Whether to leave out everything in pictures but `data`. Someone else who watches the same desktop still gets it. |
| 13 | `limit` | `UInt32` | The most that pictures may take, in kilobits per second. Zero for no limit. |
| 14 | `characters` | List of [`Character`](#character) | What keys type, from a client that can't find out the layout but sees this when they are pressed. The desktop changes its layout there if it types something else. |
| 15 | `areYouThere` | `Void` | From a client that has heard nothing for a while, and can't see that the connection still works in another way. |
| 16 | `text` | `Text` | What someone has written without a key for each character, for example with an input method. The desktop types it. |
| 17 | `setAccess` | [`Change`](#change) | Only the desktop's owner can do this. |
| 18 | `remove` | `UInt64` | Ends the connection of the person with this number. Only for the owner too. |
| 19 | `askForPeople` | `Void` | Instead of hello, from the owner's own programs on the same computer. The answer is `people`, also to `setAccess` and `remove`, and then the connection ends. |
| 20 | `offerText` | `Void` | Not used any more. `copied` has taken its place. |
| 21 | `paste` | `Text` | The same. |
| 22 | `clipboard` | `Text` | The same. |
| 23 | `signIn` | [`SignIn`](#signin) | Always first with a shared server. Someone signs in there, picks a desktop, and then says hello to that desktop over the same connection. |
| 24 | `answer` | `Text` | To `question`. |
| 25 | `openDesktop` | `UInt32` | The display number of one from `signedIn`. |
| 26 | `startDesktop` | [`NewDesktop`](#newdesktop) |  |
| 27 | `comesFrom` | `Text` | The IP address of the person, before hello. Only from programs on the desktop's own computer, which pass a connection on. |
| 28 | `certificates` | List of `Data` | Between the two parts of a shared server, after `comesFrom`: the certificate whose key the person has, and those that vouch for it. |
| 29 | `askForControl` | `Void` | The owner sees that this person asks, in the list of people. |
| 30 | `draw` | [`Line`](#line) | Over the desktop, for everyone else. The person is always this one. |
| 31 | `clearDrawings` | `Void` | This person's own, or everyone's if the desktop's owner asks. |
| 32 | `undoDrawing` | `Void` | This person's last one. |
| 33 | `light` | [`Light`](#light) |  |
| 34 | `pointAs` | [`Look`](#look) | How the others see this person's pointer from now on. |
| 35 | `fitEveryone` | `Bool` | Whether the desktop may only be as large as `Fit` says. Only the owner decides this. |
| 36 | `managedDevice` | `Void` | Only from a shared server, before `comesFrom`: the person's computer is managed. |
| 37 | `samlForm` | `Data` | Between the two parts of a shared server, after `comesFrom`: what a browser has brought from the organization's SAML provider. The answer is `signInAt`, for that browser. |
| 38 | `askForQuality` | `Void` | The answer is `quality`. |
| 39 | `say` | [`Message`](#message) | In the chat, for everyone who may use it. |
| 40 | `react` | [`Reaction`](#reaction) | To a message in the chat. |
| 41 | `unsay` | `UInt64` | Deletes the message with this number. The owner can delete any. |
| 42 | `typing` | `Void` | This person is writing in the chat. Sent again while that goes on. |
| 43 | `stopAnswer` | `UInt64` | Of an agent, in the message with this number. |
| 44 | `decide` | [`Decision`](#decision) | Answers what an agent asks in its message. |
| 45 | `erase` | [`Mark`](#mark) | A drawing over the desktop: this person's own, or any for the owner. |
| 46 | `onBoard` | [`OnBoard`](#onboard) |  |
| 47 | `files` | [`FilesWanted`](#fileswanted) |  |
| 48 | `listen` | `Bool` | Whether this person wants to hear the desktop. Not until they say so. |
| 49 | `speak` | [`Sound`](#sound) | What this person's microphone hears, while `wantMicrophone` names an app. |
| 50 | `copied` | [`Clipboard`](#clipboard) | On this person's computer. |
| 51 | `film` | [`Filmed`](#filmed) | What this person's camera sees, while `wantCamera` names an app. |
| 52 | `finger` | [`Finger`](#finger) | It comes again several times a second while it touches, like keys. |
| 53 | `stylus` | [`Stylus`](#stylus) | The same, also while it is near. |
| 54 | `gamepad` | [`Gamepad`](#gamepad) | So does this while anything on it is pressed. |
| 55 | `cardReaders` | List of [`CardReader`](#cardreader) | All of this person's, again after each change, once `wantCards` is true. |
| 56 | `cardAnswer` | [`CardAnswer`](#cardanswer) |  |
| 57 | `securityKeys` | List of [`SecurityKey`](#securitykey) | All that this person has plugged in, again after each change, once `wantKeys` is true. |
| 58 | `keyAnswer` | [`KeyAnswer`](#keyanswer) |  |
| 59 | `devices` | List of [`Device`](#device) | All that this person connects to the desktop, again after each change, once `mayConnect` is true. |
| 60 | `serial` | [`Serial`](#serial) |  |
| 61 | `usb` | [`Usb`](#usb) |  |
| 62 | `mouse3d` | [`Mouse3d`](#mouse3d) | This comes again several times a second too, while it isn't in its middle or a button is down. |
| 63 | `arrange` | List of [`Monitor`](#monitor) | Instead of `resize`, from someone who wants the desktop on several monitors: where each is in the picture. |
| 64 | `closeApp` | `Void` | Someone has closed the window where they see an app. The app may ask something before it ends. |
| 65 | `makeCode` | `Text` | The owner wants to go on with another device. This is where this one has reached the desktop, such as `fae://server:8032`, or empty if that was in another way than over the network. |
| 66 | `openDesktopOn` | [`Spot`](#spot) | Like `openDesktop`, to a gateway. |
| 67 | `ask` | `Text` | Between the two parts of a shared server, instead of `signIn`: what an administrator wants to know or do, as JSON. |
| 68 | `announce` | `Text` | Instead of hello, from the owner's own programs: a message for everyone who is connected. |
| 69 | `unused69` | `Data` |  |
| 70 | `unused70` | `Data` |  |
| 71 | `record` | `Bool` | Starts or ends the recording of the desktop. |
| 72 | `remember` | `UInt32` | How many minutes of its past the desktop keeps from now on. Zero stops that, and what there is stays until it is too old. |
| 73 | `recordings` | [`RecordingsWanted`](#recordingswanted) |  |
| 74 | `arrived` | [`Arrived`](#arrived) |  |
| 75 | `channels` | List of `Text` | The names of those for which this person's client has a program. |
| 76 | `channel` | [`Channel`](#channel) | Also the first message from a program on the desktop's own computer, instead of hello, with `open`. |
| 77 | `decodesAv1` | `Bool` | Whether this client can decode AV1 with a color for each pixel, from now on. A desktop may then use that if the client asks for less data. |
| 78 | `call` | [`InCall`](#incall) | Joins the call, changes something about it, or leaves it. |
| 79 | `talk` | [`Sound`](#sound) | What this person's microphone hears, for the call. |
| 80 | `showFace` | [`Filmed`](#filmed) | What this person's camera sees, for the call. |
| 81 | `screenRate` | `UInt16` | How many pictures per second this person's screen can show, whenever that changes. The desktop may then draw as many. Clients that don't say it have 60. |
| 82 | `passwordStart` | `Data` | OPAQUE's first message, after `askPassword`. |
| 83 | `signature` | `Data` | The answer to `sign`, in the form of `ssh-keygen -Y sign`. |
| 84 | `identified` | `Text` | Only from the service, before `comesFrom`: whom it has signed in, as JSON. Without it, it is the desktop's owner. |
| 85 | `clippings` | [`Clippings`](#clippings) | Nothing about the clipboard history comes before `start`. |
| 86 | `video` | [`VideoRate`](#videorate) | How much video may take for this person, from now on. |

### Arrived

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `picture` | `UInt64` | The number of the last one that was decoded. |
| 1 | `waited` | `UInt32` | In microseconds, from when all of it was there until it was decoded. The connection isn't to blame for this time. |
| 2 | `there` | `UInt64` | In microseconds, when all of it was there, by a clock of the client that only goes forward. It shows whether pictures come further apart than they were sent. Zero if the client doesn't say. |

### ToClient

Exactly one of these at a time.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `welcome` | [`Welcome`](#welcome) | The answer to hello. |
| 1 | `refused` | `Text` | Why, for a person to read. The connection ends. |
| 2 | `picture` | [`Picture`](#picture) |  |
| 3 | `cursor` | [`Cursor`](#cursor) |  |
| 4 | `ended` | `Text` | The desktop has ended, and why. |
| 5 | `passwordAnswer` | `Data` | OPAQUE's second message, for `passwordStart`. |
| 6 | `here` | `Void` | The answer to areYouThere. |
| 7 | `people` | List of [`Person`](#person) | Everyone who is connected, at the start and whenever that changes. |
| 8 | `clipboard` | `Text` | Not used any more. `copied` has taken its place. |
| 9 | `wantClipboard` | `Void` | The same. |
| 10 | `blocked` | `Text` | Something this person tried isn't allowed, and why. |
| 11 | `question` | [`Question`](#question) | Something that signing in needs. There can be several. |
| 12 | `signedIn` | [`SignedIn`](#signedin) |  |
| 13 | `banner` | `Text` | What the administrator wants people to read before they sign in, in Markdown. The managed service's page for browsers already has it. |
| 14 | `openedDesktop` | `UInt32` | The answer to `openDesktop` and `startDesktop`, unless refused. |
| 15 | `signInAt` | `Text` | The provider's page, for the person's browser. What comes back from there goes into a new `signIn`, over another connection. |
| 16 | `shown` | [`Shown`](#shown) |  |
| 17 | `fit` | [`Fit`](#fit) | Only for the owner. |
| 18 | `blockCapture` | `Bool` | Whether other programs may not capture the window. Comes before the first picture, and whenever it changes. |
| 19 | `quality` | [`Quality`](#quality) |  |
| 20 | `mayChat` | `Bool` | At the start if this person may, and whenever it changes. |
| 21 | `said` | List of [`Said`](#said) | What someone has written in the chat, or what was written before this person came. The same number again means that the message has changed. |
| 22 | `typing` | List of `UInt64` | The others who are writing in the chat, whenever that changes. |
| 23 | `mayUseBoard` | `Bool` | The whiteboard. False until this comes, and then `board` follows. |
| 24 | `board` | [`Shown`](#shown) | What is new on it. There is no light. |
| 25 | `files` | [`FilesTold`](#filestold) |  |
| 26 | `mayListen` | `Bool` | To the desktop's sound. False until this comes. |
| 27 | `sound` | [`Sound`](#sound) |  |
| 28 | `wantMicrophone` | `Text` | The app that records now. Empty if none does, or this person may not speak. |
| 29 | `copied` | [`Clipboard`](#clipboard) | In the desktop. |
| 30 | `wantCamera` | [`WantedCamera`](#wantedcamera) |  |
| 31 | `filmed` | `UInt64` | The number of the `film` that has just arrived. |
| 32 | `shake` | [`Shake`](#shake) |  |
| 33 | `wantCards` | `Bool` | Whether apps look for smart cards, and this person may offer theirs. |
| 34 | `cardCall` | [`CardCall`](#cardcall) | Each gets one answer, and those for one card come one after the other. |
| 35 | `wantKeys` | `Bool` | Whether this person may offer their security keys. |
| 36 | `keyCall` | [`KeyCall`](#keycall) |  |
| 37 | `mayConnect` | `Bool` | Whether this person may connect devices to the desktop. |
| 38 | `serial` | [`Serial`](#serial) |  |
| 39 | `usb` | [`Usb`](#usb) |  |
| 40 | `monitors` | List of [`Monitor`](#monitor) | Where the desktop's monitors are in its picture, whenever that changes, and at the start if there are several. |
| 41 | `app` | [`App`](#app) | Only from a desktop that shows one app and nothing else, at the start and whenever this changes. |
| 42 | `code` | [`Code`](#code) | The answer to `makeCode`. |
| 43 | `openedDesktopOn` | [`Spot`](#spot) | Like `openedDesktop`, from a gateway. |
| 44 | `notes` | List of [`Note`](#note) | Between the two parts of a gateway, before `signedIn`: what lets the person in on each server. |
| 45 | `report` | `Text` | The answer to `ask`, as JSON, and to a note with an administrator's order. |
| 46 | `announcement` | `Text` | From the administrator. It stays until the person has read it. |
| 47 | `waiting` | `Text` | Why a new desktop takes longer than usual. |
| 48 | `unused48` | `Data` |  |
| 49 | `unused49` | `Data` |  |
| 50 | `recording` | [`Recording`](#recording) | At the start, and whenever it changes. |
| 51 | `recordings` | [`RecordingsTold`](#recordingstold) |  |
| 52 | `channel` | [`Channel`](#channel) |  |
| 53 | `mayCall` | [`MayCall`](#maycall) | False for both until this comes. |
| 54 | `callers` | List of [`Caller`](#caller) | Everyone in the call. Empty if there is none. It comes whenever this changes. |
| 55 | `voices` | [`Sound`](#sound) | Of the others in the call, already mixed, only for those who are in it. |
| 56 | `face` | [`Face`](#face) |  |
| 57 | `faceArrived` | `UInt64` | The number of the `showFace` that has just arrived. The next can follow. |
| 58 | `wantFace` | `Void` | Someone needs the next `showFace` to be whole. |
| 59 | `askPassword` | `Void` | The person's password, which only `passwordStart` and `passwordProof` say something about. So the client also finds out whether this is the right server. |
| 60 | `sign` | [`Sign`](#sign) |  |
| 61 | `goTo` | `UInt16` | Sign in at this port instead, on the same computer. |
| 62 | `clippings` | [`Clippings`](#clippings) |  |
| 63 | `problem` | [`Problem`](#problem) | Only for the owner, at the start and whenever it changes. |

### Problem

With the computer that the desktop is on, and what someone can do about it.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `title` | `Text` | Empty once it is over. |
| 1 | `text` | `Text` |  |
| 2 | `command` | `Text` | For a terminal there. |

### Sign

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `key` | `Data` | One of those in `signIn`. |
| 1 | `challenge` | `Data` | The client signs this after the SHA-256 hash of the certificate that it sees, for the namespace `fae`. So nobody in between can use the signature. |

### Spot

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `server` | `Text` | What the gateway calls it. |
| 1 | `display` | `UInt32` |  |

### Note

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `server` | `Text` | What the gateway calls it. |
| 1 | `note` | `Data` | For `signIn`. |

### Code

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `link` | `Text` | For a browser. Empty if the network can't reach the desktop. |
| 1 | `squares` | `Data` | The same link as a QR code, row by row from the top left, with one byte for each square. Zero is light. It is as wide as it is high, and has no margin. |

### App

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `title` | `Text` | Of its main window. Empty while it has none. |
| 1 | `icon` | `Data` | A PNG file. Empty if it has none, or if it is still the same. |
| 2 | `isFullScreen` | `Bool` | Whether the app wants to fill the screen. |
| 3 | `width` | `UInt16` |  |
| 4 | `height` | `UInt16` | How large the app would like the desktop to be. Zero if it doesn't ask for anything now. |

### Monitor

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `x` | `UInt16` |  |
| 1 | `y` | `UInt16` |  |
| 2 | `width` | `UInt16` |  |
| 3 | `height` | `UInt16` |  |

### Hello

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `version` | `UInt16` |  |
| 1 | `secret` | `Data` | From a link, or a token. Empty where the connection proves who it is. |
| 2 | `password` | `Data` | Not used any more, like `plainPassword`. `passwordStart` has taken its place. |
| 3 | `wantsDirect` | `Bool` | Asks for the way over the network, from a client that uses SSH. |
| 4 | `plainPassword` | `Text` |  |
| 5 | `blocksCapture` | `Bool` | Whether this client can keep other programs from capturing its window. Only its word for it. |
| 6 | `passed` | `Data` | From an earlier `welcome`, after the connection was lost for a moment. |

### Welcome

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `version` | `UInt16` |  |
| 1 | `title` | `Text` |  |
| 2 | `width` | `UInt16` |  |
| 3 | `height` | `UInt16` |  |
| 4 | `token` | `Data` | The secret for coming back, if the client needs one. |
| 5 | `port` | `UInt16` | Where to come back, if the client asked. Zero for nowhere. |
| 6 | `certificate` | `Data` | The SHA-256 hash of the certificate there. |
| 7 | `sizeStays` | `Bool` | Nobody connected can change how large the desktop is. |
| 8 | `cards` | `Data` | The addresses of the computer's network cards with six bytes each, for waking it up later. Only for the owner. |
| 9 | `passed` | `Data` | For `hello` when the connection is lost for a moment, so that nobody has to enter the desktop's password again. Empty if it has none. |

### SignIn

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `version` | `UInt16` |  |
| 1 | `account` | `Text` | On the server. It asks if this is empty. |
| 2 | `token` | `Data` | From an earlier `signedIn`, instead of an account and questions. |
| 3 | `returnTo` | `Text` | The service's own page, where the organization's provider can send the person's browser after they have signed in there. Someone who gives an account does that only if passwords aren't allowed. |
| 4 | `response` | `Text` | What the provider added to that address after the question mark. |
| 5 | `usesCertificate` | `Bool` | They are who their certificate for this connection says. |
| 6 | `ticket` | `Data` | From Kerberos, for the service `HTTP` on the server. |
| 7 | `clientPort` | `UInt16` | Where Fae's own client waits for the browser, on the person's computer. The page there sends it on after asking them. Zero for browsers. |
| 8 | `note` | `Data` | From a gateway that the server trusts, which has signed them in. |
| 9 | `keys` | `Data` | The public SSH keys that the client can sign with, one after another as SSH writes them, each with its length in four bytes before it. |
| 10 | `provesPassword` | `Bool` | Whether the client understands `askPassword`. |

### Question

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `text` | `Text` | For a person to read. It can have several lines. |
| 1 | `isSecret` | `Bool` | Whether to hide the answer while it is typed. |

### SignedIn

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `token` | `Data` | For coming back without signing in, for a while. |
| 1 | `desktops` | List of [`Desktop`](#desktop) | This person's own. |
| 2 | `missing` | List of `Text` | The servers that a gateway can't reach now. The person could have desktops there too. |
| 3 | `load` | [`Load`](#load) | Only for gateways. |
| 4 | `pools` | List of `Text` | The kinds of desktops that they can start. Empty if there is only one. |

### Load

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `used` | `Float32` | How much of its processors, memory or GPU a server uses, whichever is most. One is all. |
| 1 | `desktops` | `UInt16` | How many are open, also of others. |
| 2 | `processors` | `UInt16` |  |
| 3 | `isResting` | `Bool` | An administrator wants no new desktops there. |

### Desktop

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `display` | `UInt32` |  |
| 1 | `name` | `Text` | Empty if it has none. |
| 2 | `program` | `Text` | What it runs, such as `Xfce Session`. |
| 3 | `server` | `Text` | Where it is, if a gateway says it. |

### NewDesktop

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `size` | [`Extent`](#extent) |  |
| 1 | `name` | `Text` | Empty for none. |
| 2 | `elsewhere` | `UInt16` | How many desktops this person has on other servers. From a gateway. |
| 3 | `pool` | `Text` | One of `SignedIn.pools`. Empty if there are none. |

### Access

| Number | Value | Meaning |
| --- | --- | --- |
| 0 | `watching` | The desktop ignores this person's mouse, keyboard and size. |
| 1 | `control` |  |
| 2 | `owner` | The same, and decides about the others. |

### Person

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `number` | `UInt64` | A connection's own. It is never used again for another. |
| 1 | `name` | `Text` | From the desktop's owner, never from the person. |
| 2 | `access` | [`Access`](#access) |  |
| 3 | `isYou` | `Bool` |  |
| 4 | `asksForControl` | `Bool` |  |
| 5 | `picture` | `Data` | Of the person, as a small square JPEG. Empty if there is none. |
| 6 | `isAgent` | `Bool` | A program that people can talk to in the chat. |

### Change

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `person` | `UInt64` |  |
| 1 | `access` | [`Access`](#access) |  |

### Key

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `code` | `UInt16` | Which key on the keyboard, as Linux numbers them. |
| 1 | `down` | `Bool` |  |

### Character

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `code` | `UInt16` | Which key, as in `Key`. |
| 1 | `level` | `UInt8` | 1 with Shift, 2 with AltGr, 3 with both, 0 with neither. |
| 2 | `character` | `UInt32` | In Unicode. A combining one stands for a dead key, which adds it to the next character. Zero says that this key is AltGr itself. |

### Point

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `x` | `Int32` |  |
| 1 | `y` | `Int32` |  |

### Button

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `code` | `UInt16` | As Linux numbers them: 0x110 is left, 0x111 right. |
| 1 | `down` | `Bool` |  |

### Scroll

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `x` | `Int32` |  |
| 1 | `y` | `Int32` |  |

### Extent

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `width` | `UInt16` |  |
| 1 | `height` | `UInt16` |  |
| 2 | `percent` | `UInt16` | Only in `resize`: how large things should be. 200 for a screen with twice as many pixels. Zero if the client doesn't say. |

### Picture

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `number` | `UInt64` |  |
| 1 | `whole` | `Bool` | Whether it can be decoded without the ones before it. |
| 2 | `width` | `UInt16` |  |
| 3 | `height` | `UInt16` |  |
| 4 | `data` | `Data` | H.264 in Annex B format, BT.709 with limited range. |
| 5 | `color` | `Data` | Most decoders only know 4:2:0, where four pixels share one color. This is a second video of the same size, with what each of the four has of its own. An empty one stays as it was, but a whole picture without this has none until the next. With a and b for the color of the upper two pixels and c and d for the lower two, `data` has their average. This has 128 plus a quarter of across   = a - b + c - d down     = a + b - c - d diagonal = a - b - c + d Its Y has four parts, each half as wide and half as high: on the left those for U, on the right those for V, above `across` and below `down`. Its U and V have `diagonal`. |
| 6 | `coarse` | `Data` | Where `color` is out of date, so that four pixels share one color until it is sent again. Counts blocks of 16 by 16 pixels in rows from the top, those at the edges too: one byte for how many are up to date, the next for how many are not, and so on. More than 255 are 255, 0 and the rest. After the last byte, all are up to date. |
| 7 | `strips` | List of [`Strip`](#strip) | The original pixels of blocks that are still. They cover the video there. |
| 8 | `exact` | `Data` | Which blocks have that now, counted in the same way: first how many don't. In all others, the video counts again. |
| 9 | `format` | [`Format`](#format) | Of `data`. It changes only with a whole picture. |

### Format

| Number | Value | Meaning |
| --- | --- | --- |
| 0 | `h264` |  |
| 1 | `av1` | Only for those who can decode it. It has a color for each pixel (4:4:4), so it needs no `color`. Each picture is one temporal unit in the low-overhead format. |

### Strip

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `row` | `UInt16` | Of blocks, from the top. |
| 1 | `blocks` | `Data` | Which ones in this row, counted in the same way. |
| 2 | `pixels` | `Data` | The pixels of these blocks side by side, with a byte each for red, green and blue. What each pixel adds to the one on its left (all colors are 0 before the first one of a line) makes three planes, one after the other: blue, green minus blue, and green minus red. Numbers that don't fit into a byte start over. Together they are one Zstandard frame. |

### Cursor

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `width` | `UInt16` | Zero hides it. |
| 1 | `height` | `UInt16` |  |
| 2 | `hotspotX` | `UInt16` |  |
| 3 | `hotspotY` | `UInt16` |  |
| 4 | `pixels` | `Data` | RGBA rows from the top. Color is multiplied by alpha. |

### Shown

What the others show, whenever it changes. In this order.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `cleared` | List of `UInt64` | Whose drawings are gone. Zero for everyone's. |
| 1 | `lines` | List of [`Line`](#line) |  |
| 2 | `pointers` | List of [`Pointer`](#pointer) |  |
| 3 | `undone` | List of `UInt64` | Whose last drawing is gone. This counts after `cleared`. |
| 4 | `light` | [`Light`](#light) | Only if it has changed. |
| 5 | `erased` | List of [`Mark`](#mark) | This counts before `lines` too. |

### Fit

The largest desktop that nobody has to shrink. All zero if nobody else is there.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `width` | `UInt16` |  |
| 1 | `height` | `UInt16` |  |
| 2 | `isOn` | `Bool` | When this changes, clients send `resize` again. |

### Quality

How this person gets the picture at the moment.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `kilobitsPerSecond` | `UInt32` | The most that the video takes now. |
| 1 | `limit` | [`Limit`](#limit) |  |
| 2 | `onGpu` | `Bool` | Whether a GPU encodes it. |
| 3 | `missed` | `UInt32` | Pictures of the desktop that this person didn't get, since the last answer. |
| 4 | `processor` | `Float32 = -1` | How busy the desktop's computer is. One is all of it, and less than zero unknown. |
| 5 | `graphics` | `Float32 = -1` | The same for its GPUs. |

### Limit

What keeps the picture from being better.

| Number | Value | Meaning |
| --- | --- | --- |
| 0 | `nothing` |  |
| 1 | `connection` |  |
| 2 | `person` | What they said with `limit`. |

### Message

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `text` | `Text` | Can have some Markdown. It is never HTML. |
| 1 | `replyTo` | `UInt64` | The number of the message that this answers. Zero for none. |
| 2 | `changes` | `UInt64` | The number of this person's message that this replaces. Zero for none. |
| 3 | `image` | `Data` | A PNG, JPEG or WebP file. Empty if there is none. |

### Reaction

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `message` | `UInt64` |  |
| 1 | `emoji` | `Text` |  |
| 2 | `isOn` | `Bool` |  |

### Said

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `number` | `UInt64` | Later ones are higher. |
| 1 | `person` | `UInt64` | They may be gone. |
| 2 | `name` | `Text` |  |
| 3 | `text` | `Text` |  |
| 4 | `time` | `UInt64` | In seconds since 1970. |
| 5 | `isYou` | `Bool` |  |
| 6 | `replyTo` | `UInt64` |  |
| 7 | `hasChanged` | `Bool` |  |
| 8 | `isGone` | `Bool` | Deleted. The rest is empty. |
| 9 | `reactions` | List of [`Reactions`](#reactions) |  |
| 10 | `image` | `Data` |  |
| 11 | `hasImage` | `Bool` | If `image` is empty, the client has it already, or it is too old. |
| 12 | `answer` | [`Answer`](#answer) | Not there if a person wrote it. |

### Decision

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `message` | `UInt64` |  |
| 1 | `choice` | `Text` | The `id` of one of the choices. |

### Answer

From an agent. The message changes while it works.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `state` | [`State`](#answerstate) |  |
| 1 | `steps` | List of [`Step`](#step) | What it has done, or is doing. |
| 2 | `permission` | [`Permission`](#permission) | Not there if it doesn't ask for one now. |
| 3 | `mayDecide` | `Bool` | Whether this person can stop it and answer the question. |

### Answer.State

| Number | Value | Meaning |
| --- | --- | --- |
| 0 | `working` |  |
| 1 | `done` |  |
| 2 | `failed` |  |
| 3 | `stopped` |  |

### Step

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `title` | `Text` |  |
| 1 | `state` | [`Answer.State`](#answerstate) |  |

### Permission

What the agent wants to do. Someone has to allow it first.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `title` | `Text` |  |
| 1 | `detail` | `Text` | Such as the whole command. Only for those who may decide. |
| 2 | `choices` | List of [`Choice`](#choice) |  |

### Choice

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `id` | `Text` |  |
| 1 | `name` | `Text` |  |
| 2 | `isYes` | `Bool` |  |

### Reactions

Everyone who reacted to a message in the same way.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `emoji` | `Text` |  |
| 1 | `names` | List of `Text` |  |
| 2 | `isYours` | `Bool` | Whether this person is one of them. |

### Light

Everything but a circle is darker, to show others where to look. There is one at most.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `person` | `UInt64` | The desktop fills this in. |
| 1 | `place` | [`Point`](#point) |  |
| 2 | `radius` | `UInt16` | In pixels of the desktop. Zero is for no light. |

### Tool

| Number | Value | Meaning |
| --- | --- | --- |
| 0 | `pen` |  |
| 1 | `marker` | Wide, and what is below shows through. |
| 2 | `arrow` | From the first point to the last. Those between don't count. |
| 3 | `rectangle` | The same. |
| 4 | `oval` | The same. |
| 5 | `text` | Its first point is the top left of what is written. |

### Look

| Number | Value | Meaning |
| --- | --- | --- |
| 0 | `name` | Only the name, with a corner that points. |
| 1 | `arrow` |  |
| 2 | `dot` |  |

### Line

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `person` | `UInt64` |  |
| 1 | `starts` | `Bool` | Otherwise this continues the person's last one. |
| 2 | `points` | List of [`Point`](#point) |  |
| 3 | `tool` | [`Tool`](#tool) | Counts where it starts. |
| 4 | `number` | `UInt32` | Which one of this person's it is. They choose it, and never use one again. A part that continues a line has the same. |
| 5 | `text` | `Text` | Only for that tool, and only where it starts. |
| 6 | `size` | `UInt16` | How high a line of the text is, in pixels like the points. |

### Mark

One drawing.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `person` | `UInt64` |  |
| 1 | `number` | `UInt32` |  |

### OnBoard

The whiteboard is a white page that everyone shares, 1920 pixels wide and 1080 high. What is on it stays when whoever drew it leaves. The apps in the desktop never see it.

Exactly one of these at a time.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `draw` | [`Line`](#line) |  |
| 1 | `erase` | [`Mark`](#mark) | Anyone's. |
| 2 | `undo` | `Void` | This person's last one. |
| 3 | `clear` | `Void` | This person's own, or everything if the desktop's owner asks. |
| 4 | `point` | [`Point`](#point) |  |

### Pointer

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `person` | `UInt64` |  |
| 1 | `place` | [`Point`](#point) |  |
| 2 | `look` | [`Look`](#look) |  |

### FilesWanted

Files go in parts, in both directions, and several can be on their way at once. The client chooses a number for each and never uses one again.

Exactly one of these at a time.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `list` | `Text` | A folder on the desktop's computer. Empty for the home folder. |
| 1 | `send` | [`File`](#file) | To the desktop. The path is that of a folder, or empty for the one for downloads. The parts follow without waiting for an answer. |
| 2 | `part` | [`FilePart`](#filepart) |  |
| 3 | `get` | [`File`](#file) | From the desktop. To go on after a pause or on a new connection, `from` is how much has arrived, and `size` and `changed` are what `opened` said. Else none of them count. |
| 4 | `received` | [`FileProgress`](#fileprogress) |  |
| 5 | `stop` | `UInt64` | Either direction. |
| 6 | `getPrinted` | [`File`](#file) | The same as `get`, for what `printed` said. Its path is only to find it again. |
| 7 | `makeFolder` | [`File`](#file) | In the folder with this path, or in the one for downloads if that is empty. The answer is `done`, with the name that it has there, or `stopped`. The size doesn't count. |
| 8 | `pause` | `UInt64` | The desktop keeps what has arrived of this file, as it also does if the connection is lost. To go on, send it again with the same key. To pause a file from the desktop, stop it. |
| 9 | `forget` | `Data` | The key of a file that nobody wants to go on with. |
| 10 | `getVideo` | [`VideoOf`](#videoof) | The same as `get`, for a part of a recording as MP4. The desktop makes it first, and says with `making` how far it is. Only for those whose `mayUse` says so. |

### VideoOf

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `file` | [`File`](#file) | Its path is the recording's `id`, and `opened` has its name again. |
| 1 | `since` | `UInt32` | Both in milliseconds since the recording started. |
| 2 | `until` | `UInt32` |  |

### FilesTold

Exactly one of these at a time.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `mayUse` | [`MayUseFiles`](#mayusefiles) | At the start if this person may, and whenever it changes. |
| 1 | `folder` | [`Folder`](#folder) |  |
| 2 | `opened` | [`File`](#file) | The answer to `get`, and the parts follow. Also to `send` if that has a key and is again, and then the client sends its parts after this. They start at `from`, which is zero if the file has changed or nothing of it is there. |
| 3 | `part` | [`FilePart`](#filepart) |  |
| 4 | `received` | [`FileProgress`](#fileprogress) |  |
| 5 | `done` | [`File`](#file) | A whole file has arrived in the desktop, or a folder is there. The path is that of the folder that it is in, and the name is the one it has there. |
| 6 | `stopped` | [`FileStopped`](#filestopped) |  |
| 7 | `printed` | [`File`](#file) | This person has printed something, as PDF. There is no number. |
| 8 | `making` | [`FileMaking`](#filemaking) | Before `opened`, while the desktop makes the file. |

### FileMaking

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `number` | `UInt64` |  |
| 1 | `percent` | `UInt8` | How much of it is done. |

### File

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `number` | `UInt64` |  |
| 1 | `path` | `Text` |  |
| 2 | `name` | `Text` |  |
| 3 | `size` | `UInt64` |  |
| 4 | `isAgain` | `Bool` | The connection was lost before the answer. So this may be there already, and there is no second one if that is the same file, or an empty folder. Also after a pause. |
| 5 | `changed` | `UInt64` | Another number whenever the file has changed, for whoever has it. Zero if that isn't known, and then it always starts over. |
| 6 | `from` | `UInt64` | How much of it is there already. |
| 7 | `key` | `Data` | For files to the desktop: 16 random bytes that nobody else knows, or empty. Only the same person can go on with a file. |

### FilePart

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `number` | `UInt64` |  |
| 1 | `data` | `Data` | At most 32 KiB. |

### FileProgress

How much has arrived. Whoever sends doesn't have more on the way than the connection can carry without delay, so that the rest stays quick.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `number` | `UInt64` |  |
| 1 | `bytes` | `UInt64` |  |

### FileStopped

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `number` | `UInt64` |  |
| 1 | `reason` | `Text` | For a person to read. |

### MayUseFiles

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `send` | `Bool` |  |
| 1 | `get` | `Bool` |  |
| 2 | `makeFolders` | `Bool` | Older desktops don't know `makeFolder`, and never answer it. |
| 3 | `pause` | `Bool` | Older desktops always start over, and don't know `pause`. |
| 4 | `videos` | `Bool` | Whether they can get recordings as videos. |

### Folder

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `path` | `Text` | The whole one, without links. |
| 1 | `problem` | `Text` | Why it can't be shown, for a person to read. Else empty. |
| 2 | `entries` | List of [`Entry`](#folderentry) |  |

### Folder.Entry

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `name` | `Text` |  |
| 1 | `isFolder` | `Bool` |  |
| 2 | `size` | `UInt64` |  |
| 3 | `changed` | `UInt64` | In seconds since 1970. |

### WantedCamera

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `app` | `Text` | The one that films now. Empty if none does, or this person may not. |
| 1 | `width` | `UInt16` | The size that suits the app. Others work too. |
| 2 | `height` | `UInt16` |  |

### CardReader

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `name` | `Text` |  |
| 1 | `state` | `UInt32` | What is so has a low bit. Above 16 bits is the number of changes. |
| 2 | `about` | `Data` | What the card says about itself first, its ATR. Empty without one. |

### CardCall

Exactly one of these at a time.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `card` | `UInt32` | The desktop chooses it with `connect`, and it counts until `disconnect`. |
|  | `connect` | [`connect`](#cardcallconnect) |  |
|  | `reconnect` | [`reconnect`](#cardcallreconnect) |  |
| 8 | `disconnect` | `UInt32` | What to do with it. |
| 9 | `begin` | `Void` | Nobody else uses it until `end`. |
| 10 | `end` | `UInt32` | What to do with it. |
| 11 | `status` | `Void` |  |
|  | `transmit` | [`transmit`](#cardcalltransmit) |  |
|  | `control` | [`control`](#cardcallcontrol) |  |
| 16 | `attribute` | `UInt32` |  |
|  | `setAttribute` | [`setAttribute`](#cardcallsetattribute) |  |

### CardCall.connect

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 1 | `reader` | `Text` |  |
| 2 | `app` | `Text` | The one that wants to use it. |
| 3 | `sharing` | `UInt32` |  |
| 4 | `protocols` | `UInt32` |  |

### CardCall.reconnect

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 5 | `sharing` | `UInt32` |  |
| 6 | `protocols` | `UInt32` |  |
| 7 | `start` | `UInt32` |  |

### CardCall.transmit

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 12 | `protocol` | `UInt32` |  |
| 13 | `data` | `Data` |  |

### CardCall.control

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 14 | `code` | `UInt32` |  |
| 15 | `data` | `Data` |  |

### CardCall.setAttribute

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 17 | `attribute` | `UInt32` |  |
| 18 | `data` | `Data` |  |

### CardAnswer

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `card` | `UInt32` |  |
| 1 | `result` | `UInt32` | Zero if it worked. |
| 2 | `protocol` | `UInt32` | For `connect`, `reconnect` and `transmit`. |
| 3 | `data` | `Data` |  |

### SecurityKey

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `number` | `UInt8` | It stays the same while the key is plugged in. |
| 1 | `abilities` | `UInt8` | What it can do, from its answer to INIT. |

### KeyCall

Exactly one of these at a time.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `session` | `UInt32` | One that an app has with a key. It starts with the first command. |
|  | `command` | [`command`](#keycallcommand) | It gets one answer, before the next. |
| 5 | `cancel` | `Void` | The command, if there is one. It still gets its answer. |
| 6 | `end` | `Void` | Also ends the command. There is no answer. |

### KeyCall.command

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 1 | `key` | `UInt8` |  |
| 2 | `app` | `Text` | The one that wants to use it. |
| 3 | `code` | `UInt8` |  |
| 4 | `data` | `Data` |  |

### KeyAnswer

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `session` | `UInt32` |  |
| 1 | `code` | `UInt8` | That of the command, or the one for an error. |
| 2 | `data` | `Data` |  |

### Device

One of the person's own computer, which programs in the desktop can use like their own.

Exactly one of these at a time.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `number` | `UInt8` | It stays the same while the device is connected. |
| 1 | `name` | `Text` |  |
| 2 | `vendor` | `UInt16` | The numbers from USB, or zero. |
| 3 | `product` | `UInt16` |  |
| 4 | `serialPort` | `Void` |  |
| 5 | `usb` | [`UsbDevice`](#usbdevice) | Programs talk to it themselves. |

### UsbDevice

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `descriptors` | `Data` | That of the device, and then those of all its configurations. |
| 1 | `configuration` | `UInt8` | The one that it is in, or zero. |
| 2 | `speed` | `UInt32` | In kilobits per second. |
| 3 | `manufacturer` | `Text` |  |
| 4 | `serialNumber` | `Text` |  |

### Usb

Between a program in the desktop and a USB device. Whoever sends doesn't have more on the way than the connection can carry without delay, so that the rest stays quick.

Exactly one of these at a time.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `device` | `UInt8` |  |
| 1 | `request` | `UInt32` | The desktop chooses it, and `done` has the same. Zero for `received`. |
| 2 | `transfer` | [`UsbTransfer`](#usbtransfer) | These go to the client, which answers all but `cancel` with `done`. |
| 3 | `cancel` | `Void` |  |
| 4 | `claim` | `UInt8` | The number of an interface. |
| 5 | `release` | `UInt8` |  |
| 6 | `choose` | [`UsbSetting`](#usbsetting) |  |
| 7 | `configure` | `UInt8` |  |
| 8 | `clear` | `UInt8` | The endpoint has stopped, and should go on. |
| 9 | `reset` | `Void` |  |
| 10 | `done` | [`UsbResult`](#usbresult) | To the desktop. |
| 11 | `data` | `Data` | At most 32 KiB of a transfer: after `transfer` if it goes to the device, else before `done`. |
| 12 | `received` | `UInt64` | In both directions: how much has arrived for this device in all. Each of the others counts as the bytes in its `data`, and one more. |

### UsbTransfer

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `endpoint` | `UInt8` | As in the descriptors, or zero for control. |
| 1 | `length` | `UInt32` |  |
| 2 | `setup` | `Data` | Eight bytes, only for control. |

### UsbSetting

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `interface` | `UInt8` |  |
| 1 | `setting` | `UInt8` |  |

### UsbResult

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `status` | [`UsbStatus`](#usbstatus) |  |
| 1 | `length` | `UInt32` | How much of the transfer the device has taken or given. |

### UsbStatus

| Number | Value | Meaning |
| --- | --- | --- |
| 0 | `done` |  |
| 1 | `cancelled` |  |
| 2 | `stalled` | The device doesn't want this. |
| 3 | `gone` |  |
| 4 | `failed` |  |
| 5 | `busy` | Another program has it. |

### Serial

What happens at a serial port. The person's client does it in this order.

Exactly one of these at a time.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `device` | `UInt8` |  |
| 1 | `open` | [`SerialSettings`](#serialsettings) | To the client, also when the settings change. `lines` is the answer. |
| 2 | `close` | `Void` | To the client. To the desktop, it says that this can't be opened. |
| 3 | `data` | `Data` | In both directions. |
| 4 | `taken` | `UInt32` | To the desktop: how many bytes the port has sent since the last time. |
| 5 | `lines` | `UInt8` | Those that are on. To the client: DTR and RTS, from the lowest bit, and a break. To the desktop: CTS, DSR, RI and CD. |

### Channel

Connects a program in the desktop with one on a person's own computer.

Exactly one of these at a time.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `number` | `UInt32` | The desktop chooses it. |
| 1 | `open` | `Text` | To the client: starts its program for the channel with this name. |
| 2 | `close` | `Void` | This side sends no more. The client's program can still answer. |
| 3 | `data` | `Data` | At most 16 KiB. |
| 4 | `taken` | `UInt32` | How much of the other side's data its program has taken since the last time. Each `data` counts as its bytes and 1024 more. No side has more than 4 MiB on the way. |
| 5 | `gone` | `Void` | The other side's program has ended, or nobody could start it. |

### SerialSettings

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `speed` | `UInt32` | In bits per second. |
| 1 | `bits` | `UInt8` | In each character, from 5 to 8. |
| 2 | `stopBits` | `UInt8` | 1 or 2. |
| 3 | `parity` | [`Parity`](#parity) |  |
| 4 | `flow` | [`FlowControl`](#flowcontrol) |  |

### Parity

| Number | Value | Meaning |
| --- | --- | --- |
| 0 | `none` |  |
| 1 | `odd` |  |
| 2 | `even` |  |

### FlowControl

| Number | Value | Meaning |
| --- | --- | --- |
| 0 | `none` |  |
| 1 | `software` | With the characters XON and XOFF. |
| 2 | `hardware` | With RTS and CTS. |

### Gamepad

One of this person's gamepads, all of it each time.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `number` | `UInt8` | It stays the same while they have it. |
| 1 | `isThere` | `Bool` | If not, it is gone, and the rest means nothing. |
| 2 | `buttons` | `UInt32` | A bit for each, in the order of the web's "standard gamepad", from the lowest: the right four, down, right, left and up; the bumpers, the triggers, back and start, the two sticks; the cross, up, down, left and right; and the one in the middle. |
| 3 | `leftX` | `Int16` | To the right. |
| 4 | `leftY` | `Int16` | Down. |
| 5 | `rightX` | `Int16` |  |
| 6 | `rightY` | `Int16` |  |
| 7 | `leftTrigger` | `UInt8` | How far they are pressed. |
| 8 | `rightTrigger` | `UInt8` |  |

### Mouse3d

This person's 3D mouse, such as a SpaceMouse, all of it each time.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `vendor` | `UInt16` | From USB, or zero. |
| 1 | `product` | `UInt16` |  |
| 2 | `x` | `Int16` | How far it is pushed to the right, up, and away from the person. |
| 3 | `y` | `Int16` |  |
| 4 | `z` | `Int16` |  |
| 5 | `turnX` | `Int16` | How far it is turned around each of them. |
| 6 | `turnY` | `Int16` |  |
| 7 | `turnZ` | `Int16` |  |
| 8 | `buttons` | `UInt32` | A bit for each. |

### Shake

A game wants to shake one of this person's gamepads. Each of these takes the place of the last.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `number` | `UInt8` |  |
| 1 | `slow` | `UInt16` | How strong the motor with slow vibrations is. |
| 2 | `fast` | `UInt16` |  |
| 3 | `millis` | `UInt16` |  |

### Finger

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `number` | `UInt8` | From 0 to 31. It stays the same until the finger is up. |
| 1 | `x` | `Int32` | In 256ths of a pixel in the desktop. |
| 2 | `y` | `Int32` |  |
| 3 | `isDown` | `Bool` |  |

### Stylus

A pen, all of it each time.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `x` | `Int32` | In 256ths of a pixel in the desktop. |
| 1 | `y` | `Int32` |  |
| 2 | `pressure` | `UInt16` | All bits are the most. |
| 3 | `tiltX` | `Int8` | In degrees from upright, to the right. |
| 4 | `tiltY` | `Int8` | And towards the person. |
| 5 | `rotation` | `UInt16` | Around itself, in degrees clockwise. |
| 6 | `isNear` | `Bool` | If not, it is gone, and the rest means nothing. |
| 7 | `isDown` | `Bool` |  |
| 8 | `isEraser` | `Bool` | This is the other end. |
| 9 | `buttons` | `UInt8` | The lowest bit is the one that opens menus, like the right mouse button. The next is like the middle one. |

### Filmed

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `number` | `UInt64` | One more than the last. |
| 1 | `isWhole` | `Bool` | It doesn't need the one before. The first one is, and some later. |
| 2 | `data` | `Data` | H.264 with start codes, in 4:2:0. |

### Sound

10 ms in stereo at 48 kHz, as one Opus packet.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `number` | `UInt64` | One more than the last, also for those that aren't sent because nothing can be heard in them. |
| 1 | `packet` | `Data` |  |

### Clipboard

Either side says when something was copied there. The other one asks for what it wants of that, and gets it part by part. The desktop only asks once something there pastes.

Exactly one of these at a time.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `offer` | [`Offer`](#clipboardoffer) |  |
| 1 | `want` | [`Want`](#clipboardwant) |  |
| 2 | `part` | [`Part`](#clipboardpart) |  |

### Clipboard.Offer

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `number` | `UInt64` | Of this copy. What was offered before is gone. |
| 1 | `kinds` | List of [`CopiedKind`](#copiedkind) |  |

### Clipboard.Want

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `number` | `UInt64` |  |
| 1 | `kind` | [`CopiedKind`](#copiedkind) |  |
| 2 | `start` | `UInt64` | Up to 32 KiB from there. |

### Clipboard.Part

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `number` | `UInt64` |  |
| 1 | `kind` | [`CopiedKind`](#copiedkind) |  |
| 2 | `start` | `UInt64` |  |
| 3 | `size` | `UInt64` | Of all of it. Zero if it is gone. |
| 4 | `data` | `Data` |  |

### CopiedKind

| Number | Value | Meaning |
| --- | --- | --- |
| 0 | `text` |  |
| 1 | `richText` | HTML. |
| 2 | `image` | PNG. |

### Recording

Whether the desktop is recorded now. Everyone sees that.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `by` | `Text` | Who started it. Empty if nobody has. |
| 1 | `started` | `UInt64` | In seconds since 1970. |
| 2 | `remembers` | `UInt32` | How many minutes of its past the desktop keeps. Zero for none. |
| 3 | `mayRecord` | `Bool` | What this person may do. |
| 4 | `mayWatch` | `Bool` |  |
| 5 | `mostRemembered` | `UInt32` | What `remember` can ask for, in minutes. |

### RecordingsWanted

Exactly one of these at a time.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `list` | `Void` |  |
| 1 | `open` | `Text` | The recording with this id. Again to see how far it is now. |
| 2 | `piece` | [`WantedPiece`](#wantedpiece) |  |
| 3 | `delete` | `Text` | The answer is `list`. |
| 4 | `search` | [`Search`](#search) | The answer is `found`. |
| 5 | `apps` | [`WantedPiece`](#wantedpiece) | Those in front since this piece. |
| 6 | `ask` | [`AboutRecording`](#aboutrecording) | The answer is `answer`, again and again while it grows. |
| 7 | `stopAsking` | `Void` | Whatever was asked doesn't matter any more. |

### AboutRecording

A question for an agent, about a part of a recording. Nobody else gets to know what it says. Without a recording, it is about all of them. Then `since` and `until` don't matter, `clock` is what this person's clock says now, like 2026-12-26T09:12:00+01:00, and times in the answer have the recording in front, like [1766736720-0a1b2c3d/1:02:09].

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `number` | `UInt32` | The client chooses it. |
| 1 | `agent` | `Text` |  |
| 2 | `recording` | `Text` |  |
| 3 | `since` | `UInt32` | In milliseconds since the recording started. |
| 4 | `until` | `UInt32` | The same. |
| 5 | `clock` | `Text` | What this person's clock said when it started. |
| 6 | `text` | `Text` |  |

### Search

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `recording` | `Text` | Empty for all of them. |
| 1 | `words` | `Text` | They have to be together in a line, in any order. |
| 2 | `app` | `Text` | Only while this one is in front. Empty for all of them. |
| 3 | `kind` | `Text` | The same for all apps that are for this, as in `Stretch`. |

### WantedPiece

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `recording` | `Text` |  |
| 1 | `number` | `UInt32` |  |

### RecordingsTold

Exactly one of these at a time.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `list` | List of [`Recorded`](#recorded) | Oldest first. |
| 1 | `opened` | [`Opened`](#recordingstoldopened) |  |
| 2 | `piece` | [`Piece`](#recordingstoldpiece) |  |
| 3 | `problem` | [`Problem`](#recordingstoldproblem) |  |
| 4 | `found` | [`Found`](#recordingstoldfound) |  |
| 5 | `apps` | [`Apps`](#recordingstoldapps) |  |
| 6 | `answer` | [`Answer`](#recordingstoldanswer) |  |

### RecordingsTold.Answer

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `number` | `UInt32` | Of the question. |
| 1 | `text` | `Text` | All of it until now, in Markdown. Times are like [1:02:09]. |
| 2 | `isDone` | `Bool` |  |
| 3 | `problem` | `Text` | Why there is no answer, or empty. |

### RecordingsTold.Found

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `words` | `Text` | What this answers. |
| 1 | `moments` | List of [`Moment`](#recordingstoldmoment) | Latest first in each recording. There can be more. |

### RecordingsTold.Moment

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `recording` | `Text` |  |
| 1 | `at` | `UInt32` | In milliseconds since the recording started. |
| 2 | `app` | `Text` |  |
| 3 | `title` | `Text` | Of the app's window. |
| 4 | `text` | `Text` | The line with the words. Empty if they are in one of the others. |
| 5 | `place` | [`Place`](#recordingstoldplace) | Of that line. |

### RecordingsTold.Place

In pixels of the desktop then.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `x` | `UInt16` |  |
| 1 | `y` | `UInt16` |  |
| 2 | `width` | `UInt16` |  |
| 3 | `height` | `UInt16` |  |

### RecordingsTold.Apps

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `recording` | `Text` |  |
| 1 | `since` | `UInt32` | The number of the first piece that this is about. |
| 2 | `stretches` | List of [`Stretch`](#recordingstoldstretch) | In order. Each goes on until the next one. |
| 3 | `icons` | List of [`AppIcon`](#recordingstoldappicon) |  |
| 4 | `busy` | List of [`Busy`](#recordingstoldbusy) | In order. In between, nobody did anything. |

### RecordingsTold.Stretch

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `at` | `UInt32` | In milliseconds since the recording started. |
| 1 | `app` | `Text` | Empty if none was in front. |
| 2 | `title` | `Text` |  |
| 3 | `kind` | `Text` | What the app is for, in a word or two. Empty if it doesn't say. |

### RecordingsTold.Busy

How much people did in a few seconds, with keys, a mouse or fingers. Not what they did.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `since` | `UInt32` | In milliseconds since the recording started. |
| 1 | `until` | `UInt32` | The same. |
| 2 | `percent` | `UInt8` | In how many of these seconds they did something. |

### RecordingsTold.AppIcon

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `app` | `Text` |  |
| 1 | `picture` | `Data` | A PNG file. |

### RecordingsTold.Opened

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `recording` | [`Recorded`](#recorded) |  |
| 1 | `pieces` | List of [`Start`](#recordingstoldstart) | In order. |

### RecordingsTold.Start

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `number` | `UInt32` |  |
| 1 | `at` | `UInt32` | In milliseconds since the recording started. |

### RecordingsTold.Piece

Each can be played without the others. A large one comes in several parts.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `recording` | `Text` |  |
| 1 | `number` | `UInt32` |  |
| 2 | `isLast` | `Bool` | The last part of this piece. |
| 3 | `data` | `Data` | Messages as they were on the way to the clients: `picture`, `cursor`, `sound`, `shown` and `people`. Before each are two numbers with four bytes, the lowest first: when it came in milliseconds since the recording started, and how many bytes it has. The first message is a whole picture. |

### RecordingsTold.Problem

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `recording` | `Text` |  |
| 1 | `reason` | `Text` |  |

### Recorded

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `id` | `Text` |  |
| 1 | `title` | `Text` | Of the desktop. |
| 2 | `by` | `Text` |  |
| 3 | `started` | `UInt64` | In seconds since 1970. |
| 4 | `milliseconds` | `UInt32` | How long it is. |
| 5 | `bytes` | `UInt64` |  |
| 6 | `isOn` | `Bool` | It still goes on. |
| 7 | `isMemory` | `Bool` | It is what a desktop remembers of its past. |

### InCall

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `isIn` | `Bool` |  |
| 1 | `isMuted` | `Bool` | Then nothing from this person's microphone is sent. |
| 2 | `hasCamera` | `Bool` |  |

### MayCall

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `joins` | `Bool` |  |
| 1 | `showsCamera` | `Bool` |  |

### Caller

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `person` | `UInt64` | As in `Person`. |
| 1 | `isMuted` | `Bool` |  |
| 2 | `hasCamera` | `Bool` |  |
| 3 | `isTalking` | `Bool` | Something can be heard from them now. |

### Face

What the camera of someone in the call sees.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `person` | `UInt64` |  |
| 1 | `picture` | [`Filmed`](#filmed) |  |

### Clippings

Something about the clipboard history of the person who is connected. `clippings.rs` in `fae-protocol` has all of them.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `about` | `Text` | As JSON. |
| 1 | `data` | `Data` | What belongs to it, such as a card. It may be encrypted. |

### VideoRate

In kilobits per second. Zero leaves it to the desktop, which looks at the size of the picture. Still pictures don't count.

| Number | Name | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `ideal` | `UInt32` | What it takes if the connection carries that. |
| 1 | `most` | `UInt32` | What it may take for a moment, when much changes. |
