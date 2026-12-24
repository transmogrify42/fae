// Puts pictures and sound together again that came in packets of their own, so that nothing waits for
// what was lost before it. `fae-network/src/lanes` has the other side, and says more.

/** What a packet is, in its first byte. */
const HELLO = 0;
const ASK = 1;
const PICTURE = 2;
const SOUND = 3;

/** What is in front of each part of a picture. */
const HEAD = 17;

/** How many parts a block has at most. Parities have the numbers from there. */
const MOST = 128;

/** A picture is incomplete if nothing of it has come for this long. All times are in milliseconds. */
const OVER = 15;

/** How often to say what has arrived. */
const NEWS = 100;

/** How long the other side may take to answer, besides the way there and back. */
const ANSWER = 10;

/** How long to wait at most before asking for the same thing again. */
const LONGEST = 2000;

/** Nobody sends pictures this far ahead. */
const FAR = 1000;

/** How many pictures one question can be about, and how large it gets. */
const ASKED = 100;
const LARGEST_QUESTION = 1000;

/** The powers of 2 in the field with 256 elements, twice, so that sums of logarithms fit. */
const powers = new Uint8Array(510);
const logarithms = new Uint8Array(256);
for (let i = 0, value = 1; i < 510; i++) {
  powers[i] = value;
  if (i < 255) {
    logarithms[value] = i;
  }
  value <<= 1;
  if (value > 255) {
    value ^= 0x11d;
  }
}

const times = (a: number, b: number): number =>
  a && b ? powers[logarithms[a]! + logarithms[b]!]! : 0;
const inverse = (a: number): number => powers[255 - logarithms[a]!]!;

/** Adds `from` times `factor` to `to`. */
function add(to: Uint8Array, from: Uint8Array, factor: number): void {
  const table = Uint8Array.from({ length: 256 }, (_, value) => times(value, factor));
  for (let i = 0; i < from.length; i++) {
    to[i]! ^= table[from[i]!]!;
  }
}

type Part = { part: number; data: Uint8Array };

/** Finds the parts of a block that are missing. There are as many parities. */
function recover(parts: Part[], parities: Part[], missing: number[]): Part[] {
  const weight = (parity: number, part: number): number => inverse(parity ^ part);
  const sums = parities.map(({ part: parity, data }) => {
    const sum = data.slice();
    for (const { part, data } of parts) {
      add(sum, data, weight(parity, part));
    }
    return sum;
  });
  const rows = parities.map(({ part }) => Uint8Array.from(missing, (lost) => weight(part, lost)));
  for (let i = 0; i < missing.length; i++) {
    // Nothing on the diagonal of such a matrix ever becomes zero.
    const factor = inverse(rows[i]![i]!);
    const [row, sum] = [rows[i]!.slice(), sums[i]!.slice()];
    for (let j = 0; j < missing.length; j++) {
      // Adding a row times (f + 1) to itself makes it f times as much.
      const own = i === j ? factor ^ 1 : times(rows[j]![i]!, factor);
      add(rows[j]!, row, own);
      add(sums[j]!, sum, own);
    }
  }
  return missing.map((part, i) => ({ part, data: sums[i]! }));
}

class Block {
  got: Part[] = [];
  parts: number;

  constructor(parts: number) {
    this.parts = parts;
  }

  get missing(): number {
    return this.parts - this.got.length;
  }
}

class Incomplete {
  /** How many must come over the stream before this one. */
  after = 0;
  message: Uint8Array | undefined;
  blocks: Block[] = [];
  asked: number | undefined;
  /** How often. */
  times = 0;
  #last: number | undefined;
  #length = 0;
  #size = 0;

  put(length: number, block: number, part: number, data: Uint8Array): void {
    if (this.blocks.length === 0) {
      const parts = Math.ceil(length / data.length);
      const count = Math.ceil(parts / MOST);
      [this.#length, this.#size] = [length, data.length];
      this.blocks = Array.from(
        { length: count },
        (_, block) => new Block(Math.ceil((parts - block) / count)),
      );
    }
    this.#last = performance.now();
    const place = this.blocks[block];
    if (place && place.missing > 0 && place.got.every((has) => has.part !== part)) {
      place.got.push({ part, data });
    }
    if (this.blocks.every((block) => block.missing === 0)) {
      this.message = this.#join();
      this.blocks = [];
    }
  }

  #join(): Uint8Array {
    const count = this.blocks.length;
    // The last part can be longer than what is left.
    const message = new Uint8Array(this.#length + this.#size * count);
    for (const [number, { parts, got }] of this.blocks.entries()) {
      const own = got.filter(({ part }) => part < MOST);
      const has = new Set(own.map(({ part }) => part));
      const missing = Array.from({ length: parts }, (_, part) => part).filter((p) => !has.has(p));
      const parities = got.filter(({ part }) => part >= MOST);
      for (const { part, data } of own.concat(recover(own, parities, missing))) {
        message.set(data, (part * count + number) * this.#size);
      }
    }
    return message.slice(0, this.#length);
  }

  /** None for now. */
  askAt(isLast: boolean, roundTrip: number): number {
    if (this.asked === undefined) {
      return isLast && this.#last !== undefined ? this.#last + OVER : 0;
    }
    // Whatever fills the connection, more questions would make it worse.
    const wait = (roundTrip * 1.125 + ANSWER) * 2 ** Math.min(this.times - 1, 6);
    return this.asked + Math.min(wait, LONGEST);
  }
}

export class Gatherer {
  /** How many pictures came over the stream. */
  #streamed = 0;
  /** The last picture that is complete, like all before it. */
  #done = 0;
  /** In the order of their numbers. */
  #pictures = new Map<number, Incomplete>();
  #newest = 0;
  #sounds = 0;
  #roundTrip = 0;
  /** Whether the other side should hear what has arrived. */
  #owes = false;
  #told = { done: 0, at: 0 };
  #timer: number | undefined;
  #onMessage: (message: Uint8Array) => void;
  #send: (packet: Uint8Array) => void;

  /** `onMessage` gets whole messages in the right order. */
  constructor(onMessage: (message: Uint8Array) => void, send: (packet: Uint8Array) => void) {
    this.#onMessage = onMessage;
    this.#send = send;
  }

  /** Tells the other side that packets arrive. */
  hello(): void {
    this.#send(Uint8Array.of(HELLO));
  }

  /** A picture has come over the stream. */
  streamed(): void {
    this.#streamed += 1;
    this.#release();
  }

  packet(packet: Uint8Array): void {
    if (packet[0] === PICTURE) {
      this.#picture(packet);
    } else if (packet[0] === SOUND) {
      this.#sound(packet);
    }
    this.#plan();
  }

  close(): void {
    clearTimeout(this.#timer);
    this.#timer = undefined;
  }

  #picture(packet: Uint8Array): void {
    const head = new DataView(packet.buffer, packet.byteOffset, HEAD);
    const number = head.getUint32(1, true);
    this.#roundTrip = head.getUint16(15, true);
    if (number <= this.#done) {
      this.#owes = true;
      return;
    }
    if (number > this.#done + FAR) {
      return;
    }
    // Those in between that nothing came of are missing too.
    for (; this.#newest < number; this.#newest++) {
      this.#pictures.set(this.#newest + 1, new Incomplete());
    }
    const place = this.#pictures.get(number)!;
    if (!place.message) {
      place.after = head.getUint32(5, true);
      place.put(head.getUint32(9, true), packet[13]!, packet[14]!, packet.subarray(HEAD));
      this.#release();
    }
  }

  /** The first message is the new one, and the second one, if any, the one before. */
  #sound(packet: Uint8Array): void {
    const head = new DataView(packet.buffer, packet.byteOffset);
    const number = head.getUint32(1, true);
    if (number <= this.#sounds) {
      return;
    }
    const end = 13 + head.getUint32(9, true) * 8;
    if (number > this.#sounds + 1 && end < packet.length) {
      this.#onMessage(packet.slice(end));
    }
    this.#onMessage(packet.slice(5, end));
    this.#sounds = number;
  }

  /** Pictures only make sense one after the other. */
  #release(): void {
    while (true) {
      const next = this.#pictures.get(this.#done + 1);
      if (!next?.message || next.after > this.#streamed) {
        return;
      }
      this.#done += 1;
      this.#pictures.delete(this.#done);
      this.#onMessage(next.message);
    }
  }

  #askAt(number: number, picture: Incomplete): number {
    return picture.askAt(number === this.#newest, this.#roundTrip);
  }

  /** Asks as soon as something is missing. */
  #plan(): void {
    let at = this.#done > this.#told.done ? this.#told.at + NEWS : Infinity;
    if (this.#owes) {
      at = 0;
    }
    for (const [number, picture] of this.#pictures) {
      if (!picture.message) {
        at = Math.min(at, this.#askAt(number, picture));
      }
    }
    clearTimeout(this.#timer);
    const wait = at - performance.now();
    if (wait <= 0) {
      this.#ask();
    } else if (at < Infinity) {
      this.#timer = setTimeout(() => this.#plan(), wait);
    }
  }

  #ask(): void {
    const now = performance.now();
    this.#owes = false;
    this.#told = { done: this.#done, at: now };
    const packet = new Uint8Array(LARGEST_QUESTION + 6);
    const view = new DataView(packet.buffer);
    packet[0] = ASK;
    view.setUint32(1, this.#done, true);
    let end = 5;
    const say = (number: number, block: number, count: number): void => {
      if (end < LARGEST_QUESTION) {
        view.setUint32(end, number, true);
        packet.set([block, count], end + 4);
        end += 6;
      }
    };
    let asked = 0;
    for (const [number, picture] of this.#pictures) {
      if (picture.message || this.#askAt(number, picture) > now || asked === ASKED) {
        continue;
      }
      asked += 1;
      picture.asked = now;
      picture.times += 1;
      if (picture.blocks.length === 0) {
        say(number, 0, 0);
      }
      for (const [place, { missing }] of picture.blocks.entries()) {
        if (missing > 0) {
          say(number, place, missing);
        }
      }
    }
    this.#send(packet.slice(0, end));
    this.#plan();
  }
}
