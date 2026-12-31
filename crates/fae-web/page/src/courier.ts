// Brings files to the desktop and back, a few at once, without filling the connection.

import type { Film, Input, Item, ToPage, Transfer } from "./between.ts";
import { type FilePart, FilesTold, type FilesWanted } from "./messages.ts";
import { UNREADABLE } from "./tree.ts";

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
  /** Everything in a folder has the key of that folder, and the page only hears of the whole. */
  about: Transfer;
  /** The last one that it had. If an upload is paused, the desktop may still say that it is done. */
  number: bigint;
  /** On this connection. If not, it waits. */
  isGoing: boolean;
  /** It was already on its way before. */
  isAgain: boolean;
  /** To go on with an upload. Empty if the desktop can't. */
  key: Uint8Array;
  /** Another number whenever the file has changed. */
  changed: bigint;
  /** What goes to the desktop. */
  file: File | undefined;
  /** Which part of a recording it is. */
  film: Film | undefined;
  /** Where it is there, or the folder that it goes to. */
  path: string;
  /** What to upload into it once the desktop has made it. Only folders have this. */
  inside: Item[] | undefined;
  pace: Pace;
  /** How much was there already. None until the desktop says so. */
  from: number | undefined;
  read: number;
  isReading: boolean;
  /** What has arrived. The browser moves blobs to the disk if there is much. */
  blobs: Blob[];
  parts: Uint8Array<ArrayBuffer>[];
  kept: number;
  told: number;
};

/** A folder on its way to the desktop. */
type Uploading = {
  about: Transfer;
  /** What isn't a job yet, and which folder in the desktop it goes to. */
  waiting: { item: Item; path: string }[];
  count: number;
  /** Without the files that are on their way. */
  bytes: number;
  /** How many didn't get there, and what happened to the first. */
  lost: number;
  problem: string;
  /** The folder in the desktop that it is in, once it is there. */
  place: string | undefined;
  told: number;
};

/** How many there are with those inside of them, and their size. */
function sum(items: Item[]): { count: number; size: number } {
  let [count, size] = [items.length, 0];
  for (const { is } of items) {
    if (is instanceof File) {
      size += is.size;
    } else if (typeof is !== "string") {
      const inside = sum(is);
      count += inside.count;
      size += inside.size;
    }
  }
  return { count, size };
}

const TOO_OLD = "Folders can only be uploaded after this virtual desktop is restarted.";

const UNEXPECTED = "The desktop sent something unexpected.";

const WISHES = [
  "upload",
  "upload folder",
  "fill folder",
  "download",
  "export video",
  "stop copying",
  "pause copying",
  "resume copying",
] as const;

export type Wish = Extract<Input, { does: (typeof WISHES)[number] }>;

export function isWish(data: { does: string }): data is Wish {
  return (WISHES as readonly string[]).includes(data.does);
}

export class Courier {
  #canMakeFolders = false;
  /** Whether the desktop keeps what has arrived there. */
  #canPause = false;
  /** Files that nobody wants any more. If this connection is lost, the desktop may not know it. */
  #cancelled: Uint8Array[] = [];
  /** Of a folder, only those that are next. */
  #jobs = new Set<Job>();
  #folders = new Map<number, Uploading>();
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

  /** What was on its way has to be asked for again. */
  connected(): void {
    this.#jobs.forEach((job) => {
      job.isAgain ||= job.isGoing;
      job.isGoing = false;
      job.number = 0n;
    });
    this.#cancelled.splice(0).forEach((key) => this.#ask(key));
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
      case "export video":
        this.#addVideo(wish);
        break;
      case "upload folder":
        this.#addFolder(wish);
        break;
      case "fill folder":
        this.#fill(wish.key, wish.is);
        break;
      case "stop copying": {
        for (const job of this.#jobs) {
          const { about, number, isGoing, key } = job;
          if (about.key !== wish.key) {
            continue;
          }
          if (isGoing) {
            this.#send((message) => (message.stop = number));
          }
          this.#forget(key);
          this.#jobs.delete(job);
        }
        this.#folders.delete(wish.key);
        break;
      }
      case "pause copying":
        this.#pause(wish.key);
        break;
      case "resume copying":
        this.#resume(wish.key);
    }
    this.#begin();
  }

  /** Nothing of it stays in the desktop. */
  #forget(key: Uint8Array): void {
    if (key.length > 0) {
      this.#ask(key);
      this.#cancelled.push(key);
    }
  }

  #ask(forget: Uint8Array): void {
    this.#send((message) => message._initForget(forget.length).copyBuffer(forget));
  }

  /** What the page hears of: a folder, or a file alone. */
  #whole(key: number): Transfer | undefined {
    const isIt = ({ about }: Job): boolean => about.key === key;
    return this.#folders.get(key)?.about ?? [...this.#jobs].find(isIt)?.about;
  }

  #pause(key: number): void {
    const about = this.#whole(key);
    // It may have arrived a moment ago.
    if (about?.state !== "going") {
      return;
    }
    about.state = "paused";
    this.#tell({ tells: "copying", transfer: { ...about } });
    for (const job of this.#jobs) {
      // Folders are made at once, so there is nothing to pause.
      if (job.about.key !== key || job.inside || !job.isGoing) {
        continue;
      }
      const { number } = job;
      job.isGoing = false;
      job.isAgain = true;
      if (job.key.length > 0) {
        this.#send((message) => (message.pause = number));
      } else {
        // Its rest comes later, and nothing else about this one matters.
        job.number = 0n;
        this.#send((message) => (message.stop = number));
      }
    }
  }

  #resume(key: number): void {
    const about = this.#whole(key);
    if (about?.state === "paused") {
      about.state = this.#folders.has(key) ? "going" : "waiting";
      this.#tell({ tells: "copying", transfer: { ...about } });
    }
  }

  #add(name: string, size: number, path: string, file?: File, isPrint = false): void {
    const about = describe(++this.#keys, name, size, file !== undefined, isPrint);
    this.#say(this.#start(about, path, file));
  }

  #addVideo(film: Film): void {
    const about = describe(++this.#keys, film.name, 0, false);
    const job = this.#start(about, film.recording);
    job.film = film;
    this.#say(job);
  }

  #start(about: Transfer, path: string, file?: File, inside?: Item[]): Job {
    const job: Job = {
      about,
      number: 0n,
      isGoing: false,
      isAgain: false,
      key: new Uint8Array(),
      changed: BigInt(Math.max(0, file?.lastModified ?? 0)),
      file,
      film: undefined,
      path,
      inside,
      pace: new Pace(),
      from: undefined,
      read: 0,
      isReading: false,
      blobs: [],
      parts: [],
      kept: 0,
      told: 0,
    };
    this.#jobs.add(job);
    return job;
  }

  #addFolder({ key, name, folder: path }: Extract<Wish, { does: "upload folder" }>): void {
    const about = describe(key, name, 0, true);
    if (this.#canMakeFolders) {
      const top = { item: { name, is: [] }, path };
      const empty = { count: 0, bytes: 0, lost: 0, problem: "", place: undefined, told: 0 };
      this.#folders.set(key, { about, waiting: [top], ...empty });
    } else {
      Object.assign(about, { state: "failed", text: TOO_OLD });
    }
    this.#tell({ tells: "copying", transfer: { ...about } });
  }

  #fill(key: number, is: Item["is"]): void {
    const folder = this.#folders.get(key);
    // Someone may have stopped it.
    if (folder) {
      const top = folder.waiting[0]!.item;
      top.is = is;
      const { count, size } = sum([top]);
      folder.count = count - 1;
      Object.assign(folder.about, { size, state: "going" });
      this.#sayFolder(folder);
    }
  }

  /** Makes the next part of a folder a job. Returns whether there was one. */
  #takePart(): boolean {
    // Before a folder is going, nobody has read what is in it.
    const isNext = ({ about, waiting }: Uploading): boolean =>
      about.state === "going" && waiting.length > 0;
    const folder = [...this.#folders.values()].find(isNext);
    if (!folder) {
      return false;
    }
    const { item, path } = folder.waiting.pop()!;
    const { name, is } = item;
    const { key } = folder.about;
    if (is instanceof File) {
      this.#start(describe(key, name, is.size, true), path, is);
    } else if (typeof is === "string") {
      this.#finishPart(folder, describe(key, name, 0, true), undefined, "failed", is);
    } else {
      this.#start(describe(key, name, 0, true), path, undefined, is);
    }
    return true;
  }

  #begin(): void {
    for (;;) {
      const jobs = [...this.#jobs];
      const going = jobs.filter(({ isGoing }) => isGoing);
      if (going.length >= AT_ONCE) {
        return;
      }
      const isNext = ({ isGoing, about: { key } }: Job): boolean =>
        !isGoing && this.#whole(key)?.state !== "paused";
      const job = jobs.find(isNext);
      if (!job) {
        if (this.#takePart()) {
          continue;
        }
        return;
      }
      const number = ++this.#numbers;
      if (job.file && this.#canPause && job.key.length === 0) {
        job.key = crypto.getRandomValues(new Uint8Array(16));
      }
      // The desktop says first how much of it is there.
      const asks = job.isAgain && job.key.length > 0;
      const { about, changed, key, film } = job;
      const has = job.file ? 0 : about.bytes;
      if (job.file && !asks) {
        about.bytes = 0;
      }
      about.state = "going";
      Object.assign(job, { number, isGoing: true, pace: new Pace(), told: 0 });
      startAt(job, asks ? undefined : 0);
      this.#say(job);
      this.#send((message) => {
        const video = film && message._initGetVideo();
        if (video) {
          video.since = film.since;
          video.until = film.until;
        }
        const file = video
          ? video._initFile()
          : job.inside
            ? message._initMakeFolder()
            : job.file
              ? message._initSend()
              : job.about.isPrint
                ? message._initGetPrinted()
                : message._initGet();
        file.number = number;
        file.path = job.path;
        file.name = about.name;
        file.size = BigInt(about.size);
        file.isAgain = job.isAgain;
        file.changed = changed;
        file.from = BigInt(has);
        file._initKey(key.length).copyBuffer(key);
      });
      void this.#push(job);
    }
  }

  /** Whether this was about files on their way. */
  hear(told: FilesTold): boolean {
    switch (told.which()) {
      case FilesTold.OPENED: {
        const { number, size, name, changed, from } = told.opened;
        const job = this.#find(number);
        if (job?.isGoing) {
          this.#open(job, { size: Number(size), name, changed, from: Number(from) });
        }
        return true;
      }
      case FilesTold.MAKING: {
        const { number, percent } = told.making;
        const job = this.#find(number);
        if (job) {
          job.about.percent = percent;
          this.#say(job);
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
          job.pace.arrived(job.about.bytes - (job.from ?? 0), performance.now());
          this.#say(job, true);
          void this.#push(job);
        }
        return true;
      }
      case FilesTold.DONE: {
        const { number, path, name } = told.done;
        const job = this.#find(number);
        if (job) {
          job.about.name = name;
          this.#finish(job, "done", path);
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
      case FilesTold.MAY_USE:
        this.#canMakeFolders = told.mayUse.makeFolders;
        this.#canPause = told.mayUse.pause;
        return false;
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
    return [...this.#jobs].find((job) => job.number === number);
  }

  #finish(job: Job, state: "done" | "failed", text: string): void {
    this.#jobs.delete(job);
    const folder = this.#folders.get(job.about.key);
    if (folder) {
      this.#finishPart(folder, job.about, job.inside, state, text);
    } else {
      job.about.state = state;
      job.about.text = text;
      this.#say(job);
    }
    this.#begin();
  }

  #finishPart(
    folder: Uploading,
    about: Transfer,
    inside: Item[] | undefined,
    state: "done" | "failed",
    text: string,
  ): void {
    if (state === "failed") {
      if (folder.lost === 0) {
        folder.problem = folder.place === undefined ? text : `${about.name}: ${text}`;
      }
      folder.lost += 1 + sum(inside ?? []).count;
    } else if (inside) {
      const path = `${text === "/" ? "" : text}/${about.name}`;
      inside.forEach((item) => folder.waiting.push({ item, path }));
      if (folder.place === undefined) {
        // The one that someone has chosen.
        folder.place = text;
        folder.about.name = about.name;
      }
    } else {
      folder.bytes += about.size;
    }
    const { key } = about;
    if (folder.waiting.length === 0 && ![...this.#jobs].some((job) => job.about.key === key)) {
      this.#folders.delete(key);
      const { place, lost, count, problem } = folder;
      if (place === undefined || lost > 0) {
        folder.about.state = "failed";
        folder.about.text =
          place === undefined
            ? problem
            : `${lost} of ${count} items couldn't be uploaded. ${problem}`;
      } else {
        folder.about.state = "done";
        folder.about.text = place;
      }
      this.#tell({ tells: "copying", transfer: { ...folder.about } });
    } else {
      this.#sayFolder(folder);
    }
  }

  #sayFolder(folder: Uploading): void {
    const now = performance.now();
    if (now - folder.told > NEWS) {
      folder.told = now;
      const jobs = [...this.#jobs].filter(({ about }) => about.key === folder.about.key);
      folder.about.bytes = jobs.reduce((sum, { about }) => sum + about.bytes, folder.bytes);
      this.#tell({ tells: "copying", transfer: { ...folder.about } });
    }
  }

  /** `isMore` if it only says how far it is, which can wait. */
  #say(job: Job, isMore = false): void {
    const folder = this.#folders.get(job.about.key);
    if (folder) {
      this.#sayFolder(folder);
      return;
    }
    const now = performance.now();
    if (!isMore || now - job.told > NEWS) {
      job.told = now;
      this.#tell({ tells: "copying", transfer: { ...job.about } });
    }
  }

  /** Sends as much of it as may go now. */
  async #push(job: Job): Promise<void> {
    const { file, number, pace } = job;
    if (!file || !job.isGoing || job.from === undefined || job.isReading) {
      return;
    }
    // Someone can pause it while this waits for the disk.
    const isStill = (): boolean => job.isGoing && job.number === number;
    job.isReading = true;
    try {
      while (isStill() && pace.hasRoom && job.read < file.size) {
        if (job.kept === job.read) {
          const next = file.slice(job.read, job.read + PIECE);
          const data = new Uint8Array(await next.arrayBuffer());
          if (!isStill()) {
            return;
          }
          job.parts = [data];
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
      if (isStill() && this.#jobs.has(job)) {
        this.#send((message) => (message.stop = number));
        this.#finish(job, "failed", UNREADABLE);
      }
    }
    if (isStill()) {
      job.isReading = false;
    }
  }

  /** The desktop knows where it goes on. */
  #open(job: Job, { size, name, changed, from }: Opened): void {
    const { about, number } = job;
    if (from !== 0 && (about.isUpload ? from > about.size : from !== about.bytes)) {
      this.#send((message) => (message.stop = number));
      this.#finish(job, "failed", UNEXPECTED);
      return;
    }
    about.bytes = from;
    if (about.isUpload) {
      startAt(job, from);
      void this.#push(job);
      return;
    }
    Object.assign(about, { size, name, percent: undefined });
    job.changed = changed;
    if (from === 0) {
      Object.assign(job, { blobs: [], parts: [], kept: 0 });
    }
    this.#end(job);
  }

  #keep({ number, data }: FilePart): void {
    const job = this.#find(number);
    if (!job?.isGoing) {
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
      const type = about.isPrint
        ? "application/pdf"
        : job.film
          ? "video/mp4"
          : "application/octet-stream";
      const file = new Blob([...blobs, ...parts], { type });
      this.#tell({ tells: about.isPrint ? "printed" : "downloaded", name: about.name, file });
      this.#finish(job, "done", "");
    }
  }
}

function describe(
  key: number,
  name: string,
  size: number,
  isUpload: boolean,
  isPrint = false,
): Transfer {
  return { key, name, size, isUpload, isPrint, bytes: 0, state: "waiting", text: "" };
}

type Opened = { size: number; name: string; changed: bigint; from: number };

/** Where to go on reading what goes to the desktop. What has arrived from there stays. */
function startAt(job: Job, from: number | undefined): void {
  if (job.file) {
    const read = from ?? 0;
    Object.assign(job, { from, read, kept: read, parts: [], isReading: false });
  }
}
