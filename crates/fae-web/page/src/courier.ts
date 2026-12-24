// Brings files to the desktop and back, a few at once, without filling the connection.

import type { Input, ToPage, Transfer } from "./between.ts";
import { type FilePart, FilesTold, type FilesWanted } from "./messages.ts";

/** The desktop's own numbers for the same are in `files.rs`, which also says why. */
export const PART = 32 << 10;
const MOST = 4 << 20;
const SLACK = 30;
const LATE = 2;
const CARE = 0.1;

/** Decides how much of a file is on its way, as the desktop does for those that it sends. */
export class Pace {
  #window = 2 * PART;
  #quickest = Infinity;
  #sent = 0;
  #arrived = 0;
  #parts: { end: number; at: number }[] = [];
  #round = { ends: 0, arrived: 0, quickest: Infinity };
  #late = 0;
  #isCareful = false;

  get hasRoom(): boolean {
    const going = this.#sent - this.#arrived;
    return going === 0 || going + PART <= this.#window;
  }

  sent(bytes: number, now: number): void {
    this.#sent += bytes;
    this.#parts.push({ end: this.#sent, at: now });
  }

  arrived(all: number, now: number): void {
    const bytes = Math.min(all, this.#sent);
    const round = this.#round;
    while (this.#parts[0] && this.#parts[0].end <= bytes) {
      round.quickest = Math.min(round.quickest, now - this.#parts.shift()!.at);
    }
    const added = Math.max(0, bytes - this.#arrived);
    round.arrived += added;
    this.#arrived += added;
    if (this.#arrived < round.ends || round.quickest === Infinity) {
      return;
    }
    this.#round = { ends: this.#sent, arrived: 0, quickest: Infinity };
    this.#quickest = Math.min(this.#quickest, round.quickest);
    if (round.quickest <= this.#quickest + SLACK) {
      const share = this.#isCareful ? CARE : 1;
      this.#window = Math.min(MOST, this.#window + round.arrived * share);
      this.#late = 0;
    } else if (++this.#late === LATE) {
      this.#window = Math.max(PART, this.#window * 0.6);
      this.#isCareful = true;
      this.#late = 0;
    }
  }
}

/** How many files are on their way at once. The others wait. */
const AT_ONCE = 4;

/** How much to read from a file, or to keep in memory of one that arrives. */
const PIECE = 4 << 20;

/** How often the page hears how far a file is. */
const NEWS = 100;

type Job = {
  about: Transfer;
  /** On this connection. Without one it waits. */
  number: bigint | undefined;
  /** What goes to the desktop. */
  file: File | undefined;
  /** Where it is there, or the folder that it goes to. */
  path: string;
  pace: Pace;
  read: number;
  isReading: boolean;
  /** What has arrived. The browser moves blobs to the disk if there is much. */
  blobs: Blob[];
  parts: Uint8Array<ArrayBuffer>[];
  kept: number;
  told: number;
};

export type Wish = Extract<Input, { does: "upload" | "download" | "stop copying" }>;

export class Courier {
  #jobs = new Map<number, Job>();
  #tell: (message: ToPage) => void;
  #send: (write: (message: FilesWanted) => void) => void;
  #keys = 0;
  #numbers = 0n;

  constructor(
    tell: (message: ToPage) => void,
    send: (write: (message: FilesWanted) => void) => void,
  ) {
    this.#tell = tell;
    this.#send = send;
  }

  /** The desktop has forgotten what was on its way before this connection. */
  connected(): void {
    this.#jobs.forEach((job) => reset(job));
    this.#begin();
  }

  wish(wish: Wish): void {
    switch (wish.does) {
      case "upload":
        wish.files.forEach((file) => this.#add(file.name, file.size, wish.folder, file));
        break;
      case "download":
        this.#add(wish.path.slice(wish.path.lastIndexOf("/") + 1), wish.size, wish.path);
        break;
      case "stop copying": {
        const number = this.#jobs.get(wish.key)?.number;
        if (number !== undefined) {
          this.#send((message) => (message.stop = number));
        }
        this.#jobs.delete(wish.key);
      }
    }
    this.#begin();
  }

  #add(name: string, size: number, path: string, file?: File, isPrint = false): void {
    const key = ++this.#keys;
    const about: Transfer = {
      key,
      name,
      size,
      isUpload: file !== undefined,
      isPrint,
      bytes: 0,
      state: "waiting",
      text: "",
    };
    const job = { about, file, path } as Job;
    reset(job);
    this.#jobs.set(key, job);
    this.#say(job);
  }

  #begin(): void {
    const jobs = [...this.#jobs.values()];
    const going = jobs.filter(({ number }) => number !== undefined);
    const waiting = jobs.filter(({ number }) => number === undefined);
    for (const job of waiting.slice(0, Math.max(0, AT_ONCE - going.length))) {
      const number = ++this.#numbers;
      job.number = number;
      job.about.state = "going";
      this.#say(job);
      this.#send((message) => {
        const file = job.file
          ? message._initSend()
          : job.about.isPrint
            ? message._initGetPrinted()
            : message._initGet();
        file.number = number;
        file.path = job.path;
        file.name = job.about.name;
        file.size = BigInt(job.about.size);
      });
      void this.#push(job);
    }
  }

  /** Whether this was about files on their way. */
  hear(told: FilesTold): boolean {
    switch (told.which()) {
      case FilesTold.OPENED: {
        const { number, size, name } = told.opened;
        const job = this.#find(number);
        if (job) {
          Object.assign(job.about, { size: Number(size), name });
          this.#end(job);
        }
        return true;
      }
      case FilesTold.PART:
        this.#keep(told.part);
        return true;
      case FilesTold.RECEIVED: {
        const { number, bytes } = told.received;
        const job = this.#find(number);
        if (job) {
          job.about.bytes = Number(bytes);
          job.pace.arrived(job.about.bytes, performance.now());
          this.#say(job, true);
          void this.#push(job);
        }
        return true;
      }
      case FilesTold.DONE: {
        const { number, path, name } = told.done;
        const job = this.#find(number);
        if (job) {
          this.#finish(job, "done", path);
          job.about.name = name;
        }
        return true;
      }
      case FilesTold.STOPPED: {
        const { number, reason } = told.stopped;
        const job = this.#find(number);
        if (job) {
          this.#finish(job, "failed", reason);
        }
        return true;
      }
      case FilesTold.PRINTED: {
        const { path, name, size } = told.printed;
        this.#add(name, Number(size), path, undefined, true);
        this.#begin();
        return true;
      }
      default:
        return false;
    }
  }

  #find(number: bigint): Job | undefined {
    return [...this.#jobs.values()].find((job) => job.number === number);
  }

  #finish(job: Job, state: "done" | "failed", text: string): void {
    this.#jobs.delete(job.about.key);
    job.about.state = state;
    job.about.text = text;
    this.#say(job);
    this.#begin();
  }

  /** `isMore` if it only says how far it is, which can wait. */
  #say(job: Job, isMore = false): void {
    const now = performance.now();
    if (!isMore || now - job.told > NEWS) {
      job.told = now;
      this.#tell({ tells: "copying", transfer: { ...job.about } });
    }
  }

  /** Sends as much of it as may go now. */
  async #push(job: Job): Promise<void> {
    const { file, number, pace } = job;
    if (!file || number === undefined || job.isReading) {
      return;
    }
    job.isReading = true;
    try {
      while (job.number === number && pace.hasRoom && job.read < file.size) {
        if (job.kept === job.read) {
          const next = file.slice(job.read, job.read + PIECE);
          job.parts = [new Uint8Array(await next.arrayBuffer())];
          job.kept += next.size;
          continue;
        }
        const piece = job.parts[0]!;
        const from = piece.length - (job.kept - job.read);
        const data = piece.subarray(from, from + PART);
        this.#send((message) => {
          const part = message._initPart();
          part.number = number;
          part._initData(data.length).copyBuffer(data);
        });
        job.read += data.length;
        pace.sent(data.length, performance.now());
      }
    } catch {
      if (job.number === number && this.#jobs.has(job.about.key)) {
        this.#send((message) => (message.stop = number));
        this.#finish(job, "failed", "This file can't be read. It may have been moved or changed.");
      }
    }
    if (job.number === number) {
      job.isReading = false;
    }
  }

  #keep({ number, data }: FilePart): void {
    const job = this.#find(number);
    if (!job) {
      return;
    }
    const { about } = job;
    // The message itself is gone after this.
    const part = data.toUint8Array().slice() as Uint8Array<ArrayBuffer>;
    job.parts.push(part);
    job.kept += part.length;
    if (job.kept >= PIECE) {
      job.blobs.push(new Blob(job.parts));
      job.parts = [];
      job.kept = 0;
    }
    about.bytes += part.length;
    this.#send((message) => {
      const progress = message._initReceived();
      progress.number = number;
      progress.bytes = BigInt(about.bytes);
    });
    this.#say(job, true);
    this.#end(job);
  }

  /** Hands it to the page if it is whole. */
  #end(job: Job): void {
    const { about, blobs, parts } = job;
    if (about.bytes === about.size) {
      // Browsers add an ending to the name if they don't know what it is.
      const type = about.isPrint ? "application/pdf" : "application/octet-stream";
      const file = new Blob([...blobs, ...parts], { type });
      this.#tell({ tells: about.isPrint ? "printed" : "downloaded", name: about.name, file });
      this.#finish(job, "done", "");
    }
  }
}

/** So that it starts from the beginning. */
function reset(job: Job): void {
  job.about.bytes = 0;
  job.about.state = "waiting";
  Object.assign(job, {
    number: undefined,
    pace: new Pace(),
    read: 0,
    isReading: false,
    blobs: [],
    parts: [],
    kept: 0,
    told: 0,
  });
}
