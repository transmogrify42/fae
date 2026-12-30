// Where the history of the clipboard is: on the server, sealed there so that only the devices of its
// owner can open it, or in this browser. The desktop doesn't see what happens in the last two, so
// this page adds to them itself.

import { History, NOW, ServerShelf, type Card, type Desk, type Holder, type Rules, type Shelf } from "./clippings.ts";
import { decode, encode, faceOf, KINDS, type Source, type Thing, TYPES } from "./face.ts";
import { BrowserShelf, deviceOfBrowser, type Settings } from "./kept-clippings.ts";
import { canSeal, codeOf, holderId, keysOf, unwrap, wrap } from "./sealing.ts";

type Bytes = Uint8Array<ArrayBuffer>;

/** Set if someone wants it in this browser. */
const HERE = "clipboard-here";

export type State = {
  rules: Rules;
  /** Those of the place where it is. */
  settings: Settings;
  isHere: boolean;
  /** Someone has to allow this browser first, and compares this code. */
  code?: string;
  /** Why there is nothing to see. */
  problem?: string;
  /** A certificate opens the sealed history. Otherwise only devices do. */
  hasCertificate: boolean;
  /** The others that open it, or ask for that. */
  holders: (Holder & { code: string })[];
};

/** Such as "Firefox on Windows", for whoever allows it. */
function nameOfBrowser(): string {
  const about = navigator.userAgent;
  const find = (names: Record<string, string>): string | undefined =>
    Object.entries(names).find(([part]) => about.includes(part))?.[1];
  // Most of them also say that they are Chrome or Safari.
  const browser = find({ "Edg/": "Edge", "Firefox/": "Firefox", "Chrome/": "Chrome", "Safari/": "Safari" });
  const system = find({ iPhone: "iPhone", iPad: "iPad", Android: "Android", Windows: "Windows", Mac: "Mac", Linux: "Linux" });
  return `${browser ?? "A browser"} on ${system ?? "another device"}`;
}

/** Of what comes from this computer. */
const NOWHERE: Source = { desktop: "", app: "", color: "", isTerminal: false };

async function thingsOf(blobs: Blob[]): Promise<Thing[]> {
  const things: Thing[] = [];
  for (const blob of blobs) {
    const kind = KINDS.find((kind) => TYPES[kind] === blob.type);
    if (kind) {
      things.push({ kind, data: new Uint8Array(await blob.arrayBuffer()) });
    }
  }
  return things;
}

/** While nothing here has the key. */
const CLOSED: Shelf = {
  list: async () => ({ clippings: [], groups: [] }),
  read: async () => new Map(),
  save: () => Promise.reject(new Error("The history isn't open")),
  put: () => Promise.reject(new Error("The history isn't open")),
  delete: async () => {},
  deleteGroup: async () => {},
  clear: async () => {},
};

export class Keeping {
  #desk: Desk;
  #rules: Rules | undefined;
  #known = "";
  /** Which history is open, so that the same one stays open. */
  #place = "";
  #here: BrowserShelf | undefined;
  /** The one of a sealed history. */
  #key: Bytes | undefined;
  #holders: Holder[] = [];
  #hasAsked = false;
  #collects = false;
  /** One thing after another. */
  #work: Promise<void> = Promise.resolve();
  /** What the desktop has said about the next thing that comes from it. */
  #copied: { number: number; source: Source; icon: Bytes } | undefined;
  #offered: { number: number; things: Blob[] } | undefined;
  /** None if there is no history here, such as on an older desktop. */
  history: History | undefined;
  state: State | undefined;
  onChange = (): void => {};
  onProblem = (_text: string): void => {};

  constructor(desk: Desk) {
    this.#desk = desk;
  }

  #then(act: () => Promise<void>): void {
    this.#work = this.#work.then(act).catch((reason: Error) => this.onProblem(reason.message));
  }

  /** The connection is new. */
  start(): void {
    this.#known = "";
    this.#hasAsked = false;
    this.#collects = false;
    this.#desk.say({ does: "start", collects: false });
  }

  follow(rules: Rules): void {
    // They come again after each list.
    const known = JSON.stringify(rules);
    if (known !== this.#known) {
      this.#known = known;
      this.#rules = rules;
      this.#then(() => this.#follow());
    }
  }

  async #follow(): Promise<void> {
    const rules = this.#rules!;
    const { signIn, certificate, settings } = rules;
    const thisComputer = rules.thisComputer && canSeal();
    const isHere = thisComputer && (localStorage.getItem(HERE) !== null || !(signIn || certificate));
    const state: State = { rules: { ...rules, thisComputer }, settings, isHere, hasCertificate: false, holders: [] };
    this.#key = undefined;
    if (isHere) {
      this.#here ??= await BrowserShelf.open();
      state.settings = this.#here.settings;
      this.#open("here", this.#here);
    } else if (settings.isSealed && (signIn || certificate)) {
      await this.#unlock(state);
    } else if (signIn) {
      this.#open("server", new ServerShelf(this.#desk));
    } else if (certificate) {
      // It needs one that has the certificate, or a safe place for a key.
      state.problem = "Open this desktop in the Fae app once, and your history starts";
      this.#open("closed", CLOSED);
    } else {
      this.#place = "";
      this.history = undefined;
    }
    const collects = isHere || this.#key !== undefined;
    if (collects !== this.#collects) {
      this.#collects = collects;
      this.#desk.say({ does: "start", collects });
    }
    this.state = state;
    this.onChange();
  }

  #open(place: string, shelf: Shelf): void {
    if (place !== this.#place) {
      this.#place = place;
      this.history = new History(shelf);
    }
  }

  async #unlock(state: State): Promise<void> {
    if (!canSeal()) {
      state.problem = "Browsers can only open your history over HTTPS. The Fae app can always do that";
      this.#open("closed", CLOSED);
      return;
    }
    const device = await deviceOfBrowser();
    const id = await holderId(device.public);
    this.#holders = (await new ServerShelf(this.#desk).list()).holders;
    state.hasCertificate = this.#holders.some(({ isCertificate }) => isCertificate);
    const own = this.#holders.find((holder) => holder.id === id);
    if (!own?.wrapped) {
      state.code = await codeOf(device.public);
      this.#open("closed", CLOSED);
      if (!own && !this.#hasAsked) {
        // Once is enough, because someone can have said no.
        this.#hasAsked = true;
        const holder = { id, name: nameOfBrowser(), isCertificate: false, public: encode(device.public), wrapped: "" };
        await this.#desk.ask({ does: "ask", holder });
      }
      return;
    }
    const key = await unwrap(decode(own.wrapped), device);
    this.#key = key;
    const others = this.#holders.filter((holder) => holder !== own);
    state.holders = await Promise.all(others.map(async (one) => ({ ...one, code: await codeOf(decode(one.public)) })));
    this.#open(`sealed ${own.wrapped}`, new ServerShelf(this.#desk, await keysOf(key)));
  }

  /** Something in the history on the server has changed. */
  changed(): void {
    if (!this.#rules?.settings.isSealed || this.state?.isHere) {
      this.onChange();
      return;
    }
    this.#then(async () => {
      const { holders } = await new ServerShelf(this.#desk).list();
      // Someone can have allowed this browser, or another one asks for that.
      if (JSON.stringify(holders) !== JSON.stringify(this.#holders)) {
        await this.#follow();
      } else {
        this.onChange();
      }
    });
  }

  keepHere(isHere: boolean): void {
    isHere ? localStorage.setItem(HERE, "yes") : localStorage.removeItem(HERE);
    this.#then(() => this.#follow());
  }

  set(settings: Settings): void {
    this.#then(async () => {
      if (this.state?.isHere) {
        await this.#here!.set(settings);
        await this.#follow();
      } else {
        await this.#desk.ask({ does: "set", ...settings });
      }
    });
  }

  allow(holder: Holder): void {
    this.#then(async () => {
      const publicKey = decode(holder.public);
      const wrapped = encode(await wrap(this.#key!, publicKey));
      // Otherwise someone could have compared the code of another one.
      const id = await holderId(publicKey);
      await this.#desk.ask({ does: "hold", holder: { ...holder, id, wrapped } });
    });
  }

  forbid(holder: Holder): void {
    this.#then(async () => {
      await this.#desk.ask({ does: "hold", holder: { ...holder, wrapped: "" } });
    });
  }

  async clear(): Promise<void> {
    await this.history?.clear();
  }

  /** `offer` lets the desktop paste what this page has. */
  async paste(card: Card, offer: (things: Blob[]) => void): Promise<void> {
    if (this.#place === "server") {
      await this.#desk.ask({ does: "paste", id: card.id });
    } else {
      const things = await this.history!.things(card);
      offer(things.map(({ kind, data }) => new Blob([data], { type: TYPES[kind] })));
    }
  }

  /** Something that is only on this computer's clipboard. */
  async cardOf(blobs: Blob[]): Promise<Card> {
    const things = await thingsOf(blobs);
    const kinds = things.map(({ kind }) => kind);
    const face = await faceOf(things, NOWHERE);
    return { id: NOW, at: Date.now(), changed: 0, bytes: 0, kinds, isKept: false, icon: "", display: 0, name: "", face };
  }

  /** The person has copied something in the desktop, and it comes next. */
  copied(number: number, source: Source, icon: Bytes): void {
    this.#copied = { number, source, icon };
  }

  arrived(number: number, things: Blob[]): void {
    const copied = this.#copied;
    if (copied?.number === number) {
      this.#copied = undefined;
      this.#collect(things, copied.source, copied.icon);
    }
  }

  /** What the person has pasted from their own computer. */
  offered(number: number, things: Blob[]): void {
    this.#offered = { number, things };
  }

  pasted(number: number): void {
    if (this.#offered?.number === number) {
      this.#collect(this.#offered.things, NOWHERE, new Uint8Array());
    }
  }

  #collect(blobs: Blob[], source: Source, icon: Bytes): void {
    this.#then(async () => {
      if (!this.#collects || !this.state?.settings.isOn) {
        return;
      }
      await this.history!.collect(await thingsOf(blobs), source, icon);
      this.onChange();
    });
  }
}
