// Carries messages through a WebSocket. Its own messages have no meaning: a message of
// ours can come in several, and several in one.

import { Message } from "capnp-es";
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

export class Connection {
  #socket: WebSocket;

  /** `onEnd` is called once, whatever happens. */
  constructor(address: string, onMessage: (message: ToClient) => void, onEnd: () => void) {
    const joiner = new Joiner();
    this.#socket = new WebSocket(address);
    this.#socket.binaryType = "arraybuffer";
    this.#socket.onmessage = ({ data }) => {
      for (const message of joiner.add(new Uint8Array(data as ArrayBuffer))) {
        onMessage(new Message(message, false).getRoot(ToClient));
      }
    };
    this.#socket.onclose = onEnd;
  }

  opened(): Promise<unknown> {
    return new Promise((resolve) => this.#socket.addEventListener("open", resolve));
  }

  /** Does nothing if there is no connection. */
  send(write: (message: ToServer) => void): void {
    if (this.#socket.readyState !== WebSocket.OPEN) {
      return;
    }
    const message = new Message();
    write(message.initRoot(ToServer));
    this.#socket.send(message.toArrayBuffer());
  }

  close(): void {
    this.#socket.close();
  }
}
