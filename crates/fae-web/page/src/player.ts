// Plays a recording: gets its pieces from the desktop, and shows what is in them at its time.

import type { Busy, Shown, Stretch, ToPage, Watched } from "./between.ts";
import { Message } from "capnp-es";
import {
  type RecordingsTold_Apps as Apps,
  type RecordingsTold_Opened as Opened,
  type RecordingsTold_Piece as PieceMessage,
  type RecordingsWanted,
  ToClient,
} from "./messages.ts";
import { type Painter, createPainter } from "./painter.ts";
import type { Strips } from "./strips.ts";
import { Pictures } from "./pictures.ts";
import type { Lane } from "./speaker.ts";

/** One message, and when it came in milliseconds since the recording started. */
export type Taped = { at: number; bytes: Uint8Array };

type Piece = { number: number; start: number };

/** How many pieces it keeps. Someone who looks for something goes back and forth. */
const KEPT = 6;

/** How often the page hears where it is. */
const NEWS = 200;

/** How often to look how far a recording is that still goes on. */
const LOOK = 2000;

/** How often to look which apps were in front since then. */
const LOOK_AT_APPS = 5000;

/** How wide a small picture is, and how long finding the right one may take. */
const SMALL = 320;
const PATIENCE = 300;

/** The schema says what this is. */
export function taken(data: Uint8Array): Taped[] {
  const view = new DataView(data.buffer, data.byteOffset, data.length);
  const all: Taped[] = [];
  for (let from = 0; from + 8 <= data.length; ) {
    const length = view.getUint32(from + 4, true);
    all.push({ at: view.getUint32(from, true), bytes: data.slice(from + 8, from + 8 + length) });
    from += 8 + length;
  }
  return all;
}

/** Which piece has this time. */
export function pieceAt(pieces: Piece[], at: number): number {
  return Math.max(0, pieces.findLastIndex(({ start }) => start <= at));
}

type Hear = (lane: Lane, number: number, packet: Uint8Array) => void;

/** Sounds get new numbers, because the numbers of those that play must go up. */
class Numbers {
  #last = 0;
  #more = 0;
  #jumps = true;

  /** What comes next is from another place. */
  jump(): void {
    this.#jumps = true;
  }

  next(number: bigint): number {
    if (this.#jumps) {
      this.#more = this.#last + 100 - Number(number);
      this.#jumps = false;
    }
    this.#last = Number(number) + this.#more;
    return this.#last;
  }
}

export class Player {
  #recording: string;
  #pictures: Pictures;
  #ask: (write: (message: RecordingsWanted) => void) => void;
  #tell: (message: ToPage) => void;
  #hear: Hear;
  #readShown: (message: ToClient) => Shown;
  #pieces: Piece[] = [];
  #loaded = new Map<number, Taped[]>();
  /** Those on their way. */
  #loading = new Map<number, { parts: Uint8Array[]; done: Promise<Taped[]>; resolve: (all: Taped[]) => void }>();
  /** The index of the piece that shows, and of the next message in it. */
  #piece = -1;
  #next = 0;
  #end = 0;
  /** It still goes on. */
  #isOn = false;
  #isPlaying = false;
  #speed = 1;
  /** Where it is, and since when. */
  #at = 0;
  #since = performance.now();
  /** Where the person wants to be. */
  #wanted: number | undefined;
  #isBusy = false;
  #wake = (): void => {};
  #isClosed = false;
  #size = "";
  /** Of the desktop, and of a call in it. */
  #sounds = { desktop: new Numbers(), call: new Numbers() };
  #timers: number[];
  #stretches: Stretch[] = [];
  #busy: Busy[] = [];
  /** The last piece that these are about. */
  #known = 0;
  #strips: Strips;
  /** For small pictures, while the large one goes on. */
  #small: { canvas: OffscreenCanvas; pictures: Pictures } | undefined;
  #peeked = 0;
  #isPeeking = false;

  constructor(
    recording: string,
    painter: Painter,
    strips: Strips,
    ask: (write: (message: RecordingsWanted) => void) => void,
    tell: (message: ToPage) => void,
    hear: Hear,
    readShown: (message: ToClient) => Shown,
  ) {
    this.#recording = recording;
    this.#pictures = new Pictures(painter, strips);
    this.#strips = strips;
    this.#ask = ask;
    this.#tell = tell;
    this.#hear = hear;
    this.#readShown = readShown;
    this.#open();
    this.#timers = [
      setInterval(() => this.#say(), NEWS),
      setInterval(() => this.#isOn && this.#open(), LOOK),
      setInterval(() => this.#isOn && this.#askForApps(), LOOK_AT_APPS),
    ];
  }

  close(): void {
    this.#isClosed = true;
    this.#timers.forEach((timer) => clearInterval(timer));
    this.#pictures.close();
    this.#small?.pictures.close();
    this.#wake();
  }

  /** Starts from here on, or a moment before the end if that is negative. */
  seek(at: number): void {
    this.#wanted = at;
    this.#wake();
  }

  play(isPlaying: boolean, speed: number): void {
    this.#move(this.#now);
    this.#isPlaying = isPlaying;
    this.#speed = speed;
    this.#sounds.desktop.jump();
    this.#sounds.call.jump();
    if (isPlaying && !this.#isOn && this.#at >= this.#end) {
      this.#wanted = 0;
    }
    this.#wake();
    this.#say();
  }

  #open(): void {
    this.#ask((message) => (message.open = this.#recording));
  }

  /** The desktop has said what there is. */
  opened({ recording, pieces }: Opened): void {
    if (recording.id !== this.#recording) {
      return;
    }
    const isFirst = this.#pieces.length === 0;
    const showing = this.#pieces[this.#piece]?.number;
    // The last one was not complete.
    const last = this.#pieces.at(-1)?.number;
    if (last !== undefined && this.#isOn) {
      this.#loaded.delete(last);
    }
    this.#pieces = pieces.map(({ number, at }) => ({ number, start: at }));
    // It can have forgotten some.
    this.#piece = this.#pieces.findIndex(({ number }) => number === showing);
    this.#isOn = recording.isOn;
    this.#end = recording.milliseconds;
    if (isFirst && this.#pieces.length > 0) {
      this.#askForApps();
      void this.#run();
    }
    this.#wake();
  }

  /** Only the last piece can have more by now. */
  #askForApps(): void {
    this.#ask((message) => {
      const wanted = message._initApps();
      wanted.recording = this.#recording;
      wanted.number = this.#known;
    });
  }

  hearApps({ recording, since, stretches, icons, busy }: Apps): void {
    if (recording !== this.#recording) {
      return;
    }
    // The answer starts with what was in front already when that piece started.
    const start = this.#pieces.find(({ number }) => number >= since)?.start ?? 0;
    this.#stretches = [
      ...this.#stretches.filter(({ at }) => at < start),
      ...stretches.map(({ at, app, title, kind }) => ({ at, app, title, kind })),
    ];
    this.#busy = [
      ...this.#busy.filter(({ until }) => until <= start),
      ...busy.map(({ since, until, percent }) => ({ since, until, percent })),
    ];
    this.#known = Math.max(since, this.#pieces.at(-1)?.number ?? 0);
    this.#tell({
      tells: "watched apps",
      stretches: this.#stretches,
      busy: this.#busy,
      icons: icons.map(({ app, picture }) => ({ app, picture: picture.toUint8Array().slice() })),
    });
  }

  /** Finds a small picture of this time. Only the last one that was asked for matters. */
  async peek(at: number): Promise<void> {
    this.#peeked = at;
    if (this.#isPeeking || this.#pieces.length === 0) {
      return;
    }
    this.#isPeeking = true;
    try {
      let done: number | undefined;
      while (done !== this.#peeked && !this.#isClosed) {
        done = this.#peeked;
        await this.#findSmall(done);
      }
    } finally {
      this.#isPeeking = false;
    }
  }

  async #findSmall(at: number): Promise<void> {
    const messages = await this.#load(pieceAt(this.#pieces, at));
    if (!this.#small) {
      const canvas = new OffscreenCanvas(1, 1);
      this.#small = { canvas, pictures: new Pictures(createPainter(canvas, this.#strips.exports), this.#strips) };
    }
    const { canvas, pictures } = this.#small;
    const start = performance.now();
    for (const message of messages) {
      const isLate = performance.now() - start > PATIENCE;
      if ((message.at > at && message !== messages[0]) || isLate || this.#peeked !== at) {
        break;
      }
      const read = new Message(message.bytes.buffer as ArrayBuffer, false).getRoot(ToClient);
      if (read.which() === ToClient.PICTURE) {
        await pictures.show(read.picture).catch(() => false);
      }
    }
    if (this.#peeked === at && !this.#isClosed) {
      const picture = await createImageBitmap(canvas, { resizeWidth: SMALL, resizeQuality: "medium" });
      this.#tell({ tells: "watched peek", at, picture });
    }
  }

  arrived(piece: PieceMessage): void {
    const loading = this.#loading.get(piece.number);
    if (piece.recording !== this.#recording || !loading) {
      return;
    }
    // The message itself is gone after this.
    loading.parts.push(piece.data.toUint8Array().slice());
    if (piece.isLast) {
      this.#loading.delete(piece.number);
      const all = new Uint8Array(loading.parts.reduce((sum, part) => sum + part.length, 0));
      let from = 0;
      for (const part of loading.parts) {
        all.set(part, from);
        from += part.length;
      }
      const messages = taken(all);
      this.#loaded.delete(piece.number);
      this.#loaded.set(piece.number, messages);
      const [oldest] = this.#loaded.keys();
      if (this.#loaded.size > KEPT) {
        this.#loaded.delete(oldest!);
      }
      loading.resolve(messages);
    }
  }

  get #now(): number {
    const now = this.#isPlaying && !this.#isBusy
      ? this.#at + (performance.now() - this.#since) * this.#speed
      : this.#at;
    return Math.min(now, Math.max(this.#end, this.#at));
  }

  #move(at: number): void {
    this.#at = at;
    this.#since = performance.now();
  }

  #say(): void {
    const start = this.#pieces[0]?.start ?? 0;
    const now: Watched = {
      start,
      at: this.#wanted !== undefined && this.#wanted >= 0 ? this.#wanted : this.#now,
      end: this.#end,
      isPlaying: this.#isPlaying,
      isOn: this.#isOn,
      isBusy: this.#isBusy,
    };
    this.#tell({ tells: "watching", now });
  }

  #load(index: number): Promise<Taped[]> {
    const { number } = this.#pieces[index]!;
    const loaded = this.#loaded.get(number);
    if (loaded) {
      return Promise.resolve(loaded);
    }
    const loading = this.#loading.get(number);
    if (loading) {
      return loading.done;
    }
    let resolve!: (all: Taped[]) => void;
    const done = new Promise<Taped[]>((one) => (resolve = one));
    this.#loading.set(number, { parts: [], done, resolve });
    this.#ask((message) => {
      const piece = message._initPiece();
      piece.recording = this.#recording;
      piece.number = number;
    });
    return done;
  }

  /** Waits this long, or until something has changed. */
  #wait(milliseconds: number): Promise<void> {
    return new Promise((resolve) => {
      const timer = setTimeout(resolve, milliseconds);
      this.#wake = () => {
        clearTimeout(timer);
        resolve();
      };
    });
  }

  async #run(): Promise<void> {
    while (!this.#isClosed) {
      if (this.#wanted !== undefined) {
        const wanted = this.#wanted < 0 ? this.#end + this.#wanted : this.#wanted;
        this.#wanted = undefined;
        await this.#jump(Math.min(Math.max(wanted, this.#pieces[0]?.start ?? 0), this.#end));
        continue;
      }
      if (!this.#isPlaying) {
        await this.#wait(1 << 30);
        continue;
      }
      const messages = await this.#hurry(this.#load(Math.max(0, this.#piece)));
      if (this.#wanted !== undefined || this.#isClosed) {
        continue;
      }
      const message = messages[this.#next];
      const following = this.#pieces[this.#piece + 1];
      if (following) {
        void this.#load(this.#piece + 1);
      }
      if (!message && following) {
        this.#piece += 1;
        this.#next = 0;
        continue;
      }
      if (!message) {
        const left = this.#end - this.#now;
        if (left > 0 || this.#isOn) {
          await this.#wait(Math.max(50, left / this.#speed));
        } else {
          this.play(false, this.#speed);
        }
        continue;
      }
      const early = (message.at - this.#now) / this.#speed;
      if (early > 1) {
        await this.#wait(early);
        continue;
      }
      this.#next += 1;
      await this.#show(message, true);
    }
  }

  /** The time stands still until this is there. */
  async #hurry<Kind>(what: Promise<Kind>): Promise<Kind> {
    this.#move(this.#now);
    this.#isBusy = true;
    const result = await what;
    this.#isBusy = false;
    this.#move(this.#at);
    return result;
  }

  /** Shows how it was then. */
  async #jump(at: number): Promise<void> {
    const index = pieceAt(this.#pieces, at);
    const messages = await this.#hurry(this.#load(index));
    if (index !== this.#piece || at < this.#at) {
      this.#piece = index;
      this.#next = 0;
      this.#tell({ tells: "watched over" });
    }
    this.#sounds.desktop.jump();
    this.#sounds.call.jump();
    this.#isBusy = true;
    // Whoever looks for something doesn't need every place on the way there.
    while (this.#wanted === undefined && !this.#isClosed && (messages[this.#next]?.at ?? Infinity) <= at) {
      await this.#show(messages[this.#next++]!, false);
    }
    this.#isBusy = false;
    this.#move(at);
    this.#say();
  }

  async #show({ bytes }: Taped, isHeard: boolean): Promise<void> {
    const message = new Message(bytes.buffer as ArrayBuffer, false).getRoot(ToClient);
    switch (message.which()) {
      case ToClient.PICTURE: {
        const { picture } = message;
        const isShown = await this.#pictures.show(picture).catch((reason: unknown) => {
          if (!this.#isClosed) {
            console.warn("Can't show a part of the recording:", reason);
          }
          return false;
        });
        if (isShown && this.#size !== `${picture.width} ${picture.height}`) {
          this.#size = `${picture.width} ${picture.height}`;
          this.#tell({ tells: "watched size", width: picture.width, height: picture.height });
        }
        break;
      }
      case ToClient.SOUND:
        if (isHeard && this.#speed === 1) {
          const { number, packet } = message.sound;
          this.#hear("desktop", this.#sounds.desktop.next(number), packet.toUint8Array());
        }
        break;
      case ToClient.VOICES:
        if (isHeard && this.#speed === 1) {
          const { number, packet } = message.voices;
          this.#hear("recorded call", this.#sounds.call.next(number), packet.toUint8Array());
        }
        break;
      case ToClient.SHOWN:
        this.#tell({ tells: "watched shown", shown: this.#readShown(message) });
        break;
      case ToClient.PEOPLE:
        this.#tell({
          tells: "watched people",
          people: message.people.map(({ number, name }) => ({ number, name })),
        });
    }
  }
}
