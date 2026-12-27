// What people copy and paste. It goes in parts, and only a few at once, so that nothing else has
// to wait long for a large image. The page has it as blobs, whose type says what they are.

import { PART } from "./courier.ts";
import { Clipboard, type Clipboard_Part as Part, type CopiedKind } from "./messages.ts";

/** In the order of `CopiedKind`. */
const TYPES = ["text/plain", "text/html", "image/png"];

/** The most of each that the clipboard carries, in bytes. The desktop has the same limits. */
const MOST = [1 << 20, 1 << 20, 32 << 20];

/** How many parts of the same thing are on their way at once. `copies.rs` says why. */
const AT_ONCE = 8;

/** Something that comes from the desktop. */
type Coming = {
  kind: CopiedKind;
  parts: Uint8Array<ArrayBuffer>[];
  bytes: number;
  /** Not known before the first part. */
  size: number | undefined;
  /** Up to where it has asked. */
  asked: number;
};

export class Copies {
  #tell: (things: Blob[], number: number) => void;
  #send: (write: (message: Clipboard) => void) => void;
  #number = 0n;
  /** What the person has copied, by kind. It only goes to the desktop once something pastes it. */
  #offered = new Map<number, Promise<ArrayBuffer>>();
  /** What was copied in the desktop, and isn't all here yet. */
  #coming: Coming[] = [];
  #answers = Promise.resolve();

  constructor(
    tell: (things: Blob[], number: number) => void,
    send: (write: (message: Clipboard) => void) => void,
  ) {
    this.#tell = tell;
    this.#send = send;
  }

  /** `pastes` is for what comes from someone's history. The page tells the desktop about that itself. */
  offer(things: Blob[], count: number, pastes: boolean): void {
    const number = (this.#number = BigInt(count));
    this.#offered = new Map(things.map((thing) => [TYPES.indexOf(thing.type), thing.arrayBuffer()]));
    if (pastes) {
      return;
    }
    this.#send((message) => {
      const offer = message._initOffer();
      offer.number = number;
      const kinds = offer._initKinds(things.length);
      [...this.#offered.keys()].forEach((kind, i) => kinds.set(i, kind as CopiedKind));
    });
  }

  hear(message: Clipboard): void {
    switch (message.which()) {
      case Clipboard.OFFER: {
        const { number, kinds } = message.offer;
        this.#coming = kinds
          .map((kind) => ({ kind, parts: [], bytes: 0, size: undefined, asked: 0 }))
          .filter(({ kind }) => TYPES[kind] !== undefined);
        this.#coming.forEach((coming) => this.#ask(coming, number));
        break;
      }
      case Clipboard.WANT: {
        const { number, kind, start } = message.want;
        // In the order of the questions.
        this.#answers = this.#answers.then(() => this.#answer(number, kind, Number(start)));
        break;
      }
      case Clipboard.PART:
        this.#gather(message.part);
    }
  }

  async #answer(number: bigint, kind: CopiedKind, start: number): Promise<void> {
    const offered = number === this.#number ? this.#offered.get(kind) : undefined;
    // Without anything in it, it says that this is gone.
    const all = await (offered ?? Promise.reject()).catch(() => new ArrayBuffer());
    this.#send((message) => {
      const part = message._initPart();
      part.number = number;
      part.kind = kind;
      part.start = BigInt(start);
      part.size = BigInt(all.byteLength);
      const data = all.slice(start, start + PART);
      part._initData(data.byteLength).copyBuffer(data);
    });
  }

  #ask(coming: Coming, number: bigint): void {
    const most = Math.min(coming.size ?? 1, coming.bytes + AT_ONCE * PART);
    for (; coming.asked < most; coming.asked += PART) {
      this.#send((message) => {
        const want = message._initWant();
        want.number = number;
        want.kind = coming.kind;
        want.start = BigInt(coming.asked);
      });
    }
  }

  #gather({ number, kind, start, size, data }: Part): void {
    const coming = this.#coming.find((one) => one.kind === kind);
    if (!coming) {
      return;
    }
    // The message itself is gone after this.
    const part = data.toUint8Array().slice() as Uint8Array<ArrayBuffer>;
    coming.size ??= Number(size);
    if (part.length === 0 || Number(start) !== coming.bytes || coming.size > MOST[kind]!) {
      // The desktop has something newer, and says so.
      this.#coming = [];
      return;
    }
    coming.parts.push(part);
    coming.bytes += part.length;
    this.#ask(coming, number);
    if (this.#coming.every((one) => one.bytes === one.size)) {
      const things = this.#coming.map((one) => new Blob(one.parts, { type: TYPES[one.kind]! }));
      this.#coming = [];
      this.#tell(things, Number(number));
    }
  }
}
