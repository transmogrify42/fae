---
title: The protocol
description: How clients reach a desktop, exchange messages with it, and cope with lost data.
sidebar:
  order: 2
---

This chapter is for developers who want to build a client, debug a connection or change the protocol. It explains
how a client reaches a desktop, how the two exchange messages, and how fast that is.
[Messages](/fae/develop/messages/) lists every message.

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
UDP port, and HTTPS uses the TCP port with the same number. The managed service listens on 443.

The messages are defined in
[`messages.capnp`](https://github.com/transmogrify42/fae/blob/main/crates/fae-protocol/schema/messages.capnp). There are two at the top: `ToServer` for everything that a client
sends, and `ToClient` for everything that it receives. Each holds exactly one of the kinds in the list.

## How messages are written

Every message uses the standard stream format of [Cap'n Proto](https://capnproto.org/encoding.html), in a single segment:

| Bytes | Content |
| --- | --- |
| 0 to 3 | The number of segments minus one. Always 0 |
| 4 to 7 | The length of the message in words of 8 bytes, lowest byte first |
| From 8 | The message |

A message from the desktop can have up to 64 MiB. A client may send up to 2 MiB, and up to 64 KiB before it has
been let in. The connection ends if a message is larger or damaged.

WebSocket frames and QUIC packets have no meaning of their own: one message can span several, and several can share one.

## Reaching a desktop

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

### Proving who someone is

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

### The managed service

With the managed service, `signIn` comes before `hello`. The service answers with `question` as often as it needs to, or with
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

With `decodesAv1`, a client says that it can decode AV1 with a color for each pixel (4:4:4). If its connection carries less than 10 Mbit/s,
or if it asks for less data, `format` can then be `av1`. `data` has all of the color in that case, so `color` stays empty. The strips work as before.
The desktop goes back to H.264 once the connection carries 15 Mbit/s, or for five minutes if encoding a picture takes more than 50 ms on average.

The client confirms each decoded picture with `arrived`, together with the time that the picture waited for the decoder. From
this the desktop calculates how much the connection carries, how long the way is, and whether the decoder is slow. A slow
connection gets smaller pictures. A slow decoder gets fewer pictures at full quality.

A client that can't decode a picture sends `startOver`, and receives a whole one.

## Keys that must not get stuck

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

### Messages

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
