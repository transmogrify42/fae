// Carries messages to the desktop and back, through WebTransport if possible. That uses QUIC,
// which copes better with bad networks. The WebSocket is for everyone else.
//
// Either way the pieces that arrive have no meaning: a message can come in several, and several
// in one.

import { Message } from "capnp-es";
import { Gatherer, Repeating } from "./lanes.ts";
import { ToClient, ToServer } from "./messages.ts";

/** The number of pieces and the length of the first one, which is the only one. */
const HEADER = 8;

/** Puts the parts of messages back together. */
export class Joiner {
  #header = new Uint8Array(HEADER);
  /** None while the header is not complete. */
  #message: Uint8Array | undefined;
  #filled = 0;

  /** Returns the messages that are complete now. */
  add(part: Uint8Array): ArrayBuffer[] {
    const complete: ArrayBuffer[] = [];
    while (part.length > 0) {
      const target = this.#message ?? this.#header;
      const taken = part.subarray(0, target.length - this.#filled);
      target.set(taken, this.#filled);
      this.#filled += taken.length;
      part = part.subarray(taken.length);
      if (this.#filled < target.length) {
        break;
      }
      if (this.#message) {
        complete.push(this.#message.buffer as ArrayBuffer);
        this.#message = undefined;
        this.#filled = 0;
      } else {
        const header = new DataView(this.#header.buffer);
        if (header.getUint32(0, true) !== 0) {
          throw new Error("A message has several pieces");
        }
        this.#message = new Uint8Array(HEADER + header.getUint32(4, true) * 8);
        this.#message.set(this.#header);
      }
    }
    return complete;
  }
}

/** How often to look whether the other side is still there. */
const LOOK = 2500;

/** Without any sign of it for this long, the connection is lost. */
const SILENCE = 10_000;

/** How long to try WebTransport. Some networks don't let it through, and don't say so. */
const PATIENCE = 3000;

/** A way to the desktop and back. */
type Way = {
  send(message: ArrayBuffer): void;
  /** Sends something that may get lost. A WebSocket can't. */
  sendPacket?(packet: Uint8Array): void;
  close(): void;
};

/** What to do with what comes back. */
type Listener = {
  onPart(part: Uint8Array): void;
  onPacket(packet: Uint8Array): void;
  /** It can be called more than once. */
  onEnd(): void;
};

/** Set when a WebSocket has worked where WebTransport hasn't, so that nobody waits again. */
const SILENT = "The server isn't responding. Check your connection, then reload this page.";

/** How many packets may wait. Browsers would keep only one. */
const PACKETS = 4096;

/** How often to tell the server that packets arrive, until one does. */
const HELLOS = 10;
const HELLO_PAUSE = 500;

/** The server takes no more at a time from a WebSocket. */
const LARGEST = 64 << 10;

let needsSocket = !("WebTransport" in globalThis);

/** After that, a failure says more about the network at that moment. */
let transportHasWorked = false;

async function open(address: string, onlySocket: boolean, listener: Listener): Promise<Way> {
  // Without encryption this is `fae tunnel`, which has only TCP.
  if (onlySocket || needsSocket || !address.startsWith("https:")) {
    return openSocket(address, listener);
  }
  try {
    const transport = await openTransport(address, listener);
    transportHasWorked = true;
    return transport;
  } catch (reason) {
    const socket = await openSocket(address, listener);
    console.info("Fae uses a WebSocket, because WebTransport doesn't work now:", reason);
    needsSocket = !transportHasWorked;
    return socket;
  }
}

async function openTransport(address: string, { onPart, onPacket, onEnd }: Listener): Promise<Way> {
  const signal = AbortSignal.timeout(PATIENCE);
  const answer = await fetch(new URL("/certificate", address), { signal });
  if (!answer.ok) {
    throw new Error("The desktop has no certificate for it");
  }
  const value = await answer.arrayBuffer();
  const transport = new WebTransport(address, {
    serverCertificateHashes: [{ algorithm: "sha-256", value }],
    congestionControl: "low-latency",
  });
  const close = (): void => {
    try {
      transport.close();
    } catch {
      // It has never been open.
    }
  };
  // Reading ends too, after the last message. Browsers complain if nobody looks at this.
  transport.closed.catch(() => {});
  const late = new Promise<never>((_, reject) =>
    signal.addEventListener("abort", () => reject(signal.reason)),
  );
  late.catch(() => {});
  try {
    signal.throwIfAborted();
    await Promise.race([transport.ready, late]);
    const stream = await Promise.race([transport.createBidirectionalStream(), late]);
    const writer = stream.writable.getWriter();
    void read(stream.readable, onPart).then(onEnd, onEnd);
    const { datagrams } = transport;
    datagrams.incomingHighWaterMark = PACKETS;
    const packets = datagrams.writable.getWriter();
    read(datagrams.readable, onPacket).catch(() => {});
    // If these fail, reading does too.
    return {
      send: (message) => void writer.write(message).catch(() => {}),
      sendPacket: (packet) => void packets.write(packet).catch(() => {}),
      close,
    };
  } catch (reason) {
    close();
    throw reason;
  }
}

async function read(stream: ReadableStream<Uint8Array>, onPart: Listener["onPart"]): Promise<void> {
  const reader = stream.getReader();
  while (true) {
    const { done, value } = await reader.read();
    if (done) {
      return;
    }
    onPart(value);
  }
}

function openSocket(address: string, { onPart, onEnd }: Listener): Promise<Way> {
  const socket = new WebSocket(address.replace("http", "ws"));
  socket.binaryType = "arraybuffer";
  socket.onmessage = ({ data }) => onPart(new Uint8Array(data as ArrayBuffer));
  return new Promise((resolve, reject) => {
    // Browsers would wait for minutes.
    const giveUp = setTimeout(() => {
      reject(new Error(SILENT));
      socket.close();
    }, SILENCE);
    socket.onopen = () => {
      clearTimeout(giveUp);
      resolve({
        send: (message) => {
          for (let at = 0; at < message.byteLength; at += LARGEST) {
            // It does nothing once the connection is closed.
            socket.send(message.slice(at, at + LARGEST));
          }
        },
        close: () => socket.close(),
      });
    };
    socket.onclose = () => {
      clearTimeout(giveUp);
      reject(new Error(SILENT));
      onEnd();
    };
  });
}

export class Connection {
  /** None until it is open. */
  #way: Way | undefined;
  #looking: number | undefined;
  #greeting: number | undefined;
  #gatherer: Gatherer;
  #repeating = new Repeating();
  #heard = 0;
  #hasEnded = false;
  /** In bytes. */
  received = 0;
  #onEnd: () => void;

  /** `onEnd` is called once, whatever happens. */
  constructor(
    address: string,
    onlySocket: boolean,
    onOpen: () => void,
    onMessage: (message: ToClient) => void,
    onEnd: () => void,
  ) {
    this.#gatherer = new Gatherer(
      ({ buffer }) => onMessage(new Message(buffer as ArrayBuffer, false).getRoot(ToClient)),
      (packet) => this.#way?.sendPacket?.(packet),
    );
    this.#onEnd = onEnd;
    const joiner = new Joiner();
    const listener: Listener = {
      onPart: (part) => {
        this.#heard = performance.now();
        this.received += part.length;
        for (const message of joiner.add(part)) {
          const read = new Message(message, false).getRoot(ToClient);
          onMessage(read);
          if (read.which() === ToClient.PICTURE) {
            this.#gatherer.streamed();
          }
        }
      },
      onPacket: (packet) => {
        this.#heard = performance.now();
        this.received += packet.length;
        clearInterval(this.#greeting);
        this.#gatherer.packet(packet);
      },
      // Until it is open, another way may still work.
      onEnd: () => this.#way && this.close(),
    };
    open(address, onlySocket, listener).then(
      (way) => {
        this.#way = way;
        if (this.#hasEnded) {
          way.close();
          return;
        }
        this.#heard = performance.now();
        this.#looking = setInterval(() => this.#look(), LOOK);
        this.#greet();
        onOpen();
      },
      () => this.close(),
    );
  }

  #greet(): void {
    let left = HELLOS;
    const greet = (): void => {
      this.#gatherer.hello();
      left -= 1;
      if (left === 0) {
        clearInterval(this.#greeting);
      }
    };
    this.#greeting = setInterval(greet, HELLO_PAUSE);
    greet();
  }

  /** The desktop does the same in ways that a page can't see. */
  #look(): void {
    const silence = performance.now() - this.#heard;
    if (silence > SILENCE) {
      this.close();
    } else if (silence > LOOK / 2) {
      this.send((message) => (message.areYouThere = true));
    }
  }

  /** For what a microphone hears, which shouldn't wait for what was lost before it. */
  say(write: (message: ToServer) => void): void {
    const message = new Message();
    write(message.initRoot(ToServer));
    const bytes = message.toArrayBuffer();
    const packet = this.#way?.sendPacket && this.#repeating.packet(new Uint8Array(bytes));
    if (packet) {
      this.#way?.sendPacket?.(packet);
    } else {
      this.#way?.send(bytes);
    }
  }

  /** Does nothing if there is no connection. */
  send(write: (message: ToServer) => void): void {
    const message = new Message();
    write(message.initRoot(ToServer));
    this.#way?.send(message.toArrayBuffer());
  }

  close(): void {
    if (this.#hasEnded) {
      return;
    }
    this.#hasEnded = true;
    clearInterval(this.#looking);
    clearInterval(this.#greeting);
    this.#gatherer.close();
    this.#way?.close();
    this.#onEnd();
  }
}
