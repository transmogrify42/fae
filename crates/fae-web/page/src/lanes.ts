// Puts pictures and sound together again that came in packets of their own, so that nothing waits for
// what was lost before it. `fae-network/src/lanes` has the other side, and says more.

/** What a packet is, in its first byte. */
const HELLO = 0;
const ASK = 1;
const PART = 2;
const SOUND = 3;
const VOICES = 5;
const PARITY = 4;
const TALK = 6;

/** What is in front of a part: its kind, its number, and how long a packet takes there and back. */
const HEAD = 7;

/** The same for a parity, which also says how many parts it covers, and its index. */
const PARITY_HEAD = 9;

/**
 * Each part starts with how many pictures came over the stream before, how much of the picture is left
 * from here on, and how much of that is in here. Parity covers this too.
 */
const PART_HEAD = 10;

/** How many parts a parity covers at most. */
const MOST = 128;

/**
 * Parts are missing if nothing has come instead of them for this long. Until then, parity that is
 * already on its way can still save them. All times are in milliseconds.
 */
const OVER = 15;

/** How often to say what has arrived. */
const NEWS = 100;

/** How long the other side may take to answer, besides the way there and back. */
const ANSWER = 10;

/** How long to wait at most before asking for the same thing again. */
const LONGEST = 2000;

/** Nobody sends parts this far ahead. */
const FAR = 200_000;

/** How large a question gets. */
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

/** Everything times everything, because looking it up is the fastest. */
const products = new Uint8Array(1 << 16);
for (let a = 1; a < 256; a++) {
  for (let b = 1; b < 256; b++) {
    products[(a << 8) | b] = powers[logarithms[a]! + logarithms[b]!]!;
  }
}

const times = (a: number, b: number): number => products[(a << 8) | b]!;
const inverse = (a: number): number => powers[255 - logarithms[a]!]!;

/** What the part with this number counts in the parity with this index. */
const weightOf = (parity: number, part: number): number =>
  inverse((MOST + (parity % MOST)) ^ (part % MOST));

/** All networks for WebTransport carry packets of this size. */
const LARGEST = 1150;

/** Puts what a microphone hears in packets. Each has the message before as well, in case that was lost. */
export class Repeating {
  #count = 0;
  #last: Uint8Array = new Uint8Array();

  /** Undefined if the message is too large. */
  packet(message: Uint8Array): Uint8Array | undefined {
    const size = 5 + message.length;
    this.#count++;
    if (size > LARGEST) {
      this.#last = new Uint8Array();
      return undefined;
    }
    const before = size + this.#last.length > LARGEST ? new Uint8Array() : this.#last;
    const packet = new Uint8Array(size + before.length);
    packet[0] = TALK;
    new DataView(packet.buffer).setUint32(1, this.#count, true);
    packet.set(message, 5);
    packet.set(before, size);
    this.#last = message;
    return packet;
  }
}

/** What some missing parts add up to. */
class Sum {
  /** How much each of them counts. None is zero. */
  parts = new Map<number, number>();
  data: Uint8Array;

  constructor(data: Uint8Array) {
    this.data = data;
  }

  /** Adds data times `factor`. If it is shorter, the rest of it counts as zeros. */
  addData(from: Uint8Array, factor: number): void {
    if (this.data.length < from.length) {
      const longer = new Uint8Array(from.length);
      longer.set(this.data);
      this.data = longer;
    }
    const to = this.data;
    const row = factor << 8;
    for (let i = 0; i < from.length; i++) {
      to[i]! ^= products[row | from[i]!]!;
    }
  }

  add(other: Sum, factor: number): void {
    for (const [part, weight] of other.parts) {
      const sum = (this.parts.get(part) ?? 0) ^ times(weight, factor);
      if (sum) {
        this.parts.set(part, sum);
      } else {
        this.parts.delete(part);
      }
    }
    this.addData(other.data, factor);
  }
}

/** Finds missing parts with parities. */
class Solver {
  /** The key is a part that counts once in this sum, and in no other one at all. */
  #sums = new Map<number, Sum>();

  /** Takes what a parity says about the missing parts. */
  learn(sum: Sum): void {
    for (const [first, other] of this.#sums) {
      const weight = sum.parts.get(first);
      if (weight) {
        sum.add(other, weight);
      }
    }
    const [first] = sum.parts;
    if (!first) {
      return;
    }
    const [part, weight] = first;
    const whole = new Sum(new Uint8Array(sum.data.length));
    whole.add(sum, inverse(weight));
    for (const other of this.#sums.values()) {
      const weight = other.parts.get(part);
      if (weight) {
        other.add(whole, weight);
      }
    }
    this.#sums.set(part, whole);
  }

  /** Returns a part that is known now, if there is one. */
  found(): [number, Uint8Array] | undefined {
    for (const [part, sum] of this.#sums) {
      if (sum.parts.size === 1) {
        this.#sums.delete(part);
        return [part, sum.data];
      }
    }
    return undefined;
  }

  /** Takes a part that was missing and has come after all. */
  know(part: number, data: Uint8Array): void {
    const own = [...this.#sums].filter(([, sum]) => sum.parts.has(part));
    own.forEach(([first]) => this.#sums.delete(first));
    for (const [, sum] of own) {
      sum.addData(data, sum.parts.get(part)!);
      sum.parts.delete(part);
      this.learn(sum);
    }
  }
}

type Head = {
  /** How many pictures come before this one over the stream. */
  after: number;
  /** How many parts the picture has from here on. */
  parts: number;
  left: number;
  size: number;
};

function headOf(part: Uint8Array): Head {
  const view = new DataView(part.buffer, part.byteOffset, PART_HEAD);
  const [left, size] = [view.getUint32(4, true), view.getUint16(8, true)];
  return { after: view.getUint32(0, true), parts: Math.ceil(left / size), left, size };
}

/** When to ask for a part, and how often that has happened. */
type Missing = { at: number; times: number };

export class Gatherer {
  /** How many pictures came over the stream. */
  #streamed = 0;
  /** What has arrived. Some that were used already stay, because parity covers them. */
  #parts = new Map<number, Uint8Array>();
  /** The first of those, and the first part that isn't here. */
  #oldest = 1;
  #next = 1;
  /** Where the next picture starts. */
  #picture = 1;
  /** Those that others came after. */
  #missing = new Map<number, Missing>();
  /** All before this one are here or missing. */
  #seen = 1;
  /** All before this one have been sent, or will be right away. */
  #end = 1;
  #last = 0;
  #solver = new Solver();
  /** The number of the last one of each kind. */
  #sounds = new Map([
    [SOUND, 0],
    [VOICES, 0],
  ]);
  #roundTrip = 0;
  /** Whether the other side should hear what has arrived. */
  #owes = false;
  #told = { next: 1, at: 0 };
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
    if (packet[0] === PART) {
      this.#part(packet);
    } else if (packet[0] === PARITY) {
      this.#parity(packet);
    } else {
      this.#sound(packet);
    }
    this.#plan();
  }

  close(): void {
    clearTimeout(this.#timer);
    this.#timer = undefined;
  }

  #part(packet: Uint8Array): void {
    const head = new DataView(packet.buffer, packet.byteOffset, HEAD);
    const number = head.getUint32(1, true);
    if (this.#arrives(number, 1, head.getUint16(5, true)) && !this.#parts.has(number)) {
      const part = packet.slice(HEAD);
      this.#solver.know(number, part);
      this.#keep(number, part);
      this.#solve();
    }
  }

  #parity(packet: Uint8Array): void {
    const head = new DataView(packet.buffer, packet.byteOffset, PARITY_HEAD);
    const start = head.getUint32(1, true);
    const [count, index] = [packet[5]!, packet[6]!];
    if (!this.#arrives(start, count, head.getUint16(7, true))) {
      return;
    }
    const sum = new Sum(packet.slice(PARITY_HEAD));
    for (let number = start; number < start + count; number++) {
      const weight = weightOf(index, number);
      const part = this.#parts.get(number);
      if (part) {
        sum.addData(part, weight);
      } else {
        sum.parts.set(number, weight);
      }
    }
    this.#solver.learn(sum);
    this.#solve();
  }

  /** Notes that something about these parts has come. Returns whether that is of any use. */
  #arrives(start: number, count: number, roundTrip: number): boolean {
    this.#roundTrip = roundTrip;
    const end = start + count;
    if (end <= this.#next) {
      this.#owes = true;
      return false;
    }
    if (start < this.#oldest || end > this.#next + FAR) {
      return false;
    }
    this.#last = performance.now();
    this.#miss(end, this.#last + OVER);
    return true;
  }

  /** Everything before `end` that isn't here is missing, and worth asking for at that time. */
  #miss(end: number, at: number): void {
    for (; this.#seen < end; this.#seen++) {
      this.#missing.set(this.#seen, { at, times: 0 });
    }
    this.#end = Math.max(this.#end, end);
  }

  #keep(number: number, part: Uint8Array): void {
    this.#missing.delete(number);
    this.#parts.set(number, part);
    this.#end = Math.max(this.#end, number + headOf(part).parts);
  }

  /** Takes all that parity has recovered. */
  #solve(): void {
    let found;
    while ((found = this.#solver.found())) {
      const [number, part] = found;
      this.#keep(number, part.subarray(0, PART_HEAD + headOf(part).size));
    }
    while (this.#parts.has(this.#next)) {
      this.#next += 1;
    }
    this.#release();
  }

  /** The first message is the new one, and the second one, if any, the one before. */
  #sound(packet: Uint8Array): void {
    const last = this.#sounds.get(packet[0]!);
    if (last === undefined) {
      return;
    }
    const head = new DataView(packet.buffer, packet.byteOffset);
    const number = head.getUint32(1, true);
    if (number <= last) {
      return;
    }
    const end = 13 + head.getUint32(9, true) * 8;
    if (number > last + 1 && end < packet.length) {
      this.#onMessage(packet.slice(end));
    }
    this.#onMessage(packet.slice(5, end));
    this.#sounds.set(packet[0]!, number);
  }

  /** Pictures only make sense one after the other. */
  #release(): void {
    while (this.#picture < this.#next) {
      const { after, parts, left, size } = headOf(this.#parts.get(this.#picture)!);
      if (this.#picture + parts > this.#next || after > this.#streamed) {
        break;
      }
      const message = new Uint8Array(left);
      for (let i = 0; i < parts; i++) {
        const part = this.#parts.get(this.#picture + i)!;
        message.set(part.subarray(PART_HEAD, PART_HEAD + left - i * size), i * size);
      }
      this.#picture += parts;
      this.#onMessage(message);
    }
    for (; this.#oldest < Math.min(this.#next - MOST, this.#picture); this.#oldest++) {
      this.#parts.delete(this.#oldest);
    }
  }

  /** Asks as soon as something is missing. */
  #plan(): void {
    let at = this.#next > this.#told.next ? this.#told.at + NEWS : Infinity;
    if (this.#owes) {
      at = 0;
    }
    if (this.#end > this.#seen) {
      at = Math.min(at, this.#last + OVER);
    }
    for (const missing of this.#missing.values()) {
      at = Math.min(at, missing.at);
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
    this.#told = { next: this.#next, at: now };
    if (this.#last + OVER <= now) {
      this.#miss(this.#end, now);
    }
    // The first part of each row, and how many there are.
    const rows: [number, number][] = [];
    for (const [number, missing] of this.#missing) {
      if (missing.at > now) {
        continue;
      }
      const row = rows.at(-1);
      if (row && row[1] < 255 && row[0] + row[1] === number) {
        row[1] += 1;
      } else if (5 * (rows.length + 2) > LARGEST_QUESTION) {
        break;
      } else {
        rows.push([number, 1]);
      }
      // Whatever fills the connection, more questions would make it worse.
      const wait = (this.#roundTrip * 1.125 + ANSWER) * 2 ** Math.min(missing.times, 6);
      missing.at = now + Math.min(wait, LONGEST);
      missing.times += 1;
    }
    const packet = new Uint8Array(5 + 5 * rows.length);
    const view = new DataView(packet.buffer);
    packet[0] = ASK;
    view.setUint32(1, this.#next, true);
    for (const [i, [start, count]] of rows.entries()) {
      view.setUint32(5 + 5 * i, start, true);
      packet[9 + 5 * i] = count;
    }
    this.#send(packet);
    this.#plan();
  }
}
