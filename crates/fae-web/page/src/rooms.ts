// The rooms of the managed service, over a connection of their own, so that no desktop and no server
// behind a gateway sees what people write there. For the worker.

import { Message } from "capnp-es";
import { Connection } from "./connection.ts";
import { type InRoom, ToClient, ToServer } from "./messages.ts";

/** How long to wait before coming back. */
const PAUSE = 5000;

export class Rooms {
  #address: string;
  #onlySocket: boolean;
  #token: () => Uint8Array;
  #onMessage: (message: ToClient) => void;
  #connection: Connection;
  /** Whether the service has let this person in. */
  #isIn = false;
  /** What people have written while the connection was lost. */
  #waiting: ((message: ToServer) => void)[] = [];

  /** `onMessage` gets the names of the rooms, and what is new in each. */
  constructor(
    address: string,
    onlySocket: boolean,
    token: () => Uint8Array,
    onMessage: (message: ToClient) => void,
  ) {
    this.#address = address;
    this.#onlySocket = onlySocket;
    this.#token = token;
    this.#onMessage = onMessage;
    this.#connection = this.#connect();
  }

  #connect(): Connection {
    let isOver = false;
    const connection: Connection = new Connection(
      this.#address,
      this.#onlySocket,
      () => {
        const token = this.#token();
        connection.send((message) => message._initJoinRooms(token.length).copyBuffer(token));
      },
      (message) => {
        const which = message.which();
        if (which === ToClient.ROOMS || which === ToClient.IN_ROOM) {
          isOver = which === ToClient.ROOMS && message.rooms.length === 0;
          this.#onMessage(message);
          this.#isIn = true;
          this.#waiting.splice(0).forEach((write) => connection.send(write));
        } else if (which === ToClient.REFUSED) {
          // Whoever signs in again gets a new page.
          isOver = true;
        }
      },
      () => {
        this.#isIn = false;
        if (!isOver) {
          setTimeout(() => (this.#connection = this.#connect()), PAUSE);
        }
      },
    );
    return connection;
  }

  /** What it is about. */
  static inside({ message }: InRoom): ToClient {
    return new Message(message.toUint8Array().slice().buffer, false).getRoot(ToClient);
  }

  send(room: string, write: (message: ToServer) => void): void {
    const inner = new Message();
    write(inner.initRoot(ToServer));
    const bytes = new Uint8Array(inner.toArrayBuffer());
    const wrap = (message: ToServer): void => {
      const what = message._initInRoom();
      what.room = room;
      what._initMessage(bytes.length).copyBuffer(bytes);
    };
    this.#isIn ? this.#connection.send(wrap) : this.#waiting.push(wrap);
  }
}
