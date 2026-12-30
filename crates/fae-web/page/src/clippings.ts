// The history of the clipboard. Something in it is a clipping, and people see it as a card. The
// messages are those of `clippings.rs` in `fae-protocol`.

import { bodyOf, type Face, faceOf, type Kind, type Source, type Thing, thingsOf } from "./face.ts";
import { idOf, type Keys, open, type Piece, seal } from "./sealing.ts";

/** What isn't encrypted, whoever has the key. */
export type Clipping = {
  id: string;
  /** In milliseconds since 1970. */
  at: number;
  /** Another one whenever its face changes. */
  changed: number;
  bytes: number;
  kinds: Kind[];
  /** It is in a group, and stays until someone deletes it. */
  isKept: boolean;
  /** The id of its app's icon. */
  icon: string;
  display: number;
  name: string;
};

type Target = "open" | "sealed" | "next";

/** The id of what is on this computer's clipboard. It only gets another one once it is pasted, because the
 * desktop has no business with it before. */
export const NOW = "now";

/** What is on the clipboard now goes first. If the history has it already, that is this card. */
export function withNow(all: Card[], now: Card | undefined): Card[] {
  if (!now) {
    return all;
  }
  const { text, picture } = now.face;
  const isSame = ({ face }: Card): boolean => face.text === text && face.picture?.jpeg === picture?.jpeg;
  const first = all.find(isSame) ?? now;
  return [first, ...all.filter((card) => card !== first)];
}

/** A device or a certificate that can open a sealed history. */
export type Holder = {
  id: string;
  name: string;
  isCertificate: boolean;
  public: string;
  wrapped: string;
};

export type Rules = {
  signIn: boolean;
  certificate: boolean;
  thisComputer: boolean;
  settings: { isOn: boolean; days: number; isSealed: boolean };
  desktop: string;
};

export type Wanted =
  | { does: "start"; collects: boolean }
  | { does: "list" | "clear" | "turn" }
  | { does: "get"; piece: Piece; ids: string[] }
  | { does: "getPart"; id: string; start: number }
  | { does: "part"; id: string; start: number; size: number }
  | { does: "save"; clipping: Clipping; into: Target }
  | { does: "put"; piece: Piece; id: string; into: Target }
  | { does: "delete"; ids: string[] }
  | { does: "deleteGroup"; id: string }
  | { does: "set"; isOn: boolean; days: number }
  | { does: "begin"; isSealed: boolean; holders: Holder[] }
  | { does: "ask" | "hold"; holder: Holder }
  | { does: "paste"; id: string }
  | { does: "pasteOffer"; number: number; kinds: Kind[]; isNew: boolean };

type Answer =
  | { tells: "list"; clippings: Clipping[]; groups: string[]; holders: Holder[] }
  | { tells: "piece"; piece: Piece; id: string }
  | { tells: "part"; id: string; start: number; size: number }
  | { tells: "done" }
  | { tells: "problem"; reason: string };

export type Told =
  | Answer
  | { tells: "rules"; rules: Rules }
  | { tells: "changed" }
  | { tells: "copied"; number: number; source: Source }
  | { tells: "pasted"; number: number };

export type Group = { name: string; color: string; at: number };

export type Card = Clipping & { face: Face };

/** The parts of a body are this large. */
const PART = 128 << 10;

/** Something random that nobody else has. */
export function fresh(): string {
  return [...crypto.getRandomValues(new Uint8Array(16))]
    .map((byte) => byte.toString(16).padStart(2, "0"))
    .join("");
}

type Answered = [Answer, Uint8Array<ArrayBuffer>][];

/** Asks the desktop. The answers come in the order of the questions. */
export class Desk {
  #tell: (about: Wanted, data: Uint8Array<ArrayBuffer>) => void;
  #waiting: {
    count: number;
    answers: Answered;
    take: (answers: Answered) => void;
    fail: (reason: Error) => void;
  }[] = [];

  constructor(tell: (about: Wanted, data: Uint8Array<ArrayBuffer>) => void) {
    this.#tell = tell;
  }

  /** For what has no answer. */
  say(wanted: Wanted, data: Uint8Array<ArrayBuffer> = new Uint8Array()): void {
    this.#tell(wanted, data);
  }

  /** `count` is how many answers there are, unless it doesn't work. */
  ask(wanted: Wanted, data?: Uint8Array<ArrayBuffer>, count = 1): Promise<Answered> {
    return new Promise((take, fail) => {
      this.#waiting.push({ count, answers: [], take, fail });
      this.say(wanted, data);
    });
  }

  hear(answer: Answer, data: Uint8Array<ArrayBuffer>): void {
    const next = this.#waiting[0];
    next?.answers.push([answer, data]);
    if (answer.tells === "problem") {
      next?.fail(new Error(answer.reason));
    } else if (next && next.answers.length < next.count) {
      return;
    } else {
      next?.take(next.answers);
    }
    this.#waiting.shift();
  }

  /** The connection has ended, and no more answers come. */
  startOver(): void {
    this.#waiting.splice(0).forEach(({ fail }) => fail(new Error("The connection was lost")));
  }
}

/** Where a history is. `shelf.rs` is one, too. */
export interface Shelf {
  /** Only if this page has them, and not the desktop. */
  keys?: Keys | undefined;
  list(): Promise<{ clippings: Clipping[]; groups: string[] }>;
  /** What is gone or damaged is left out. */
  read(piece: Piece, ids: string[]): Promise<Map<string, Uint8Array<ArrayBuffer>>>;
  /** Without a body, the one that is there stays. */
  save(clipping: Clipping, face: Face, body?: Uint8Array<ArrayBuffer>): Promise<void>;
  put(piece: "icon" | "group", id: string, data: Uint8Array<ArrayBuffer>): Promise<void>;
  delete(ids: string[]): Promise<void>;
  deleteGroup(id: string): Promise<void>;
  clear(): Promise<void>;
}

/** The one on the desktop's computer. */
export class ServerShelf implements Shelf {
  #desk: Desk;

  keys: Keys | undefined;

  constructor(desk: Desk, keys?: Keys) {
    this.#desk = desk;
    this.keys = keys;
  }

  get #target(): Target {
    return this.keys ? "sealed" : "open";
  }

  #seal(piece: Piece, id: string, data: Uint8Array<ArrayBuffer>): Promise<Uint8Array<ArrayBuffer>> {
    return this.keys ? seal(this.keys, piece, id, data) : Promise.resolve(data);
  }

  async list(): Promise<{ clippings: Clipping[]; groups: string[]; holders: Holder[] }> {
    const [[answer] = []] = await this.#desk.ask({ does: "list" });
    if (answer?.tells !== "list") {
      throw new Error("The desktop said something else");
    }
    return answer;
  }

  async read(piece: Piece, ids: string[]): Promise<Map<string, Uint8Array<ArrayBuffer>>> {
    const found = new Map<string, Uint8Array<ArrayBuffer>>();
    if (piece === "body") {
      for (const id of ids) {
        found.set(id, await this.#body(id));
      }
    } else if (ids.length > 0) {
      for (const [answer, data] of await this.#desk.ask({ does: "get", piece, ids }, undefined, ids.length)) {
        if (answer.tells === "piece" && data.length > 0) {
          found.set(answer.id, data);
        }
      }
    }
    if (this.keys) {
      for (const [id, sealed] of found) {
        const data = await open(this.keys, piece, id, sealed);
        data ? found.set(id, data) : found.delete(id);
      }
    }
    return found;
  }

  async #body(id: string): Promise<Uint8Array<ArrayBuffer>> {
    let body: Uint8Array<ArrayBuffer> | undefined;
    let at = 0;
    do {
      const [[answer, data] = []] = await this.#desk.ask({ does: "getPart", id, start: at });
      if (answer?.tells !== "part" || !data || data.length === 0) {
        throw new Error("This card is gone");
      }
      body ??= new Uint8Array(answer.size);
      body.set(data, at);
      at += data.length;
    } while (at < body.length);
    return body;
  }

  async save(clipping: Clipping, face: Face, body?: Uint8Array<ArrayBuffer>): Promise<void> {
    const { id } = clipping;
    // All of it goes at once, so that nothing else comes between its parts.
    const sealed = await this.#seal("face", id, write(face));
    const all = body && (await this.#seal("body", id, body));
    for (let start = 0; all && start < all.length; start += PART) {
      this.#desk.say({ does: "part", id, start, size: all.length }, all.slice(start, start + PART));
    }
    await this.#desk.ask({ does: "save", clipping, into: this.#target }, sealed);
  }

  async put(piece: "icon" | "group", id: string, data: Uint8Array<ArrayBuffer>): Promise<void> {
    await this.#desk.ask({ does: "put", piece, id, into: this.#target }, await this.#seal(piece, id, data));
  }

  async delete(ids: string[]): Promise<void> {
    await this.#desk.ask({ does: "delete", ids });
  }

  async deleteGroup(id: string): Promise<void> {
    await this.#desk.ask({ does: "deleteGroup", id });
  }

  async clear(): Promise<void> {
    await this.#desk.ask({ does: "clear" });
  }
}

export function write(what: unknown): Uint8Array<ArrayBuffer> {
  return new TextEncoder().encode(JSON.stringify(what));
}

function readJson<What>(data: Uint8Array): What | undefined {
  try {
    return JSON.parse(new TextDecoder().decode(data)) as What;
  } catch {
    return undefined;
  }
}

/** How many faces to ask for at once. The first ones are those that show at once. */
const FIRST = 12;
const NEXT = 60;

/** What someone sees of a history, and does with it. */
export class History {
  #shelf: Shelf;
  #faces = new Map<string, Card>();
  #icons = new Map<string, Promise<string | undefined>>();
  /** The icons that this page has added. */
  #put = new Set<string>();
  cards: Card[] = [];
  groups = new Map<string, Group>();
  /** There is something new to show. */
  onChange = (): void => {};
  #reading: Promise<void> | undefined;
  #isOld = false;

  constructor(shelf: Shelf) {
    this.#shelf = shelf;
  }

  /** Reads what is new. Whoever asks while this happens gets the next one too. */
  refresh(): Promise<void> {
    if (this.#reading) {
      this.#isOld = true;
      return this.#reading;
    }
    const read = async (): Promise<void> => {
      do {
        this.#isOld = false;
        await this.#refresh();
      } while (this.#isOld);
    };
    this.#reading = read().finally(() => (this.#reading = undefined));
    return this.#reading;
  }

  async #refresh(): Promise<void> {
    const { clippings, groups } = await this.#shelf.list();
    const found = await this.#shelf.read("group", groups);
    const all = [...found].map(([id, data]) => [id, readJson<Group>(data)] as const);
    const known = all.filter((one): one is [string, Group] => one[1] !== undefined);
    this.groups = new Map(known.sort(([, one], [, other]) => one.at - other.at));
    const show = (): void => {
      this.cards = clippings.flatMap(({ id }) => this.#faces.get(id) ?? []);
      this.onChange();
    };
    const isNew = ({ id, changed }: Clipping): boolean => this.#faces.get(id)?.changed !== changed;
    const missing = clippings.filter(isNew);
    if (missing.length === 0) {
      show();
    }
    for (let at = 0, count = FIRST; at < missing.length; at += count, count = NEXT) {
      const some = missing.slice(at, at + count);
      const faces = await this.#shelf.read(
        "face",
        some.map(({ id }) => id),
      );
      for (const clipping of some) {
        const face = faces.get(clipping.id);
        const shown = face && readJson<Face>(face);
        shown ? this.#faces.set(clipping.id, { ...clipping, face: shown }) : this.#faces.delete(clipping.id);
      }
      show();
    }
  }

  /** The address of an app's icon. */
  icon(id: string): Promise<string | undefined> {
    let icon = this.#icons.get(id);
    if (!icon) {
      icon = this.#shelf.read("icon", [id]).then((found) => {
        const data = found.get(id);
        return data && URL.createObjectURL(new Blob([data], { type: "image/png" }));
      });
      this.#icons.set(id, icon);
    }
    return icon;
  }

  async things({ id, face }: Card): Promise<Thing[]> {
    const body = (await this.#shelf.read("body", [id])).get(id);
    if (!body) {
      throw new Error("This card is gone");
    }
    return thingsOf(body, face.parts);
  }

  /** Puts something at the top. Only for a history whose keys are here. */
  async collect(things: Thing[], source: Source, icon: Uint8Array<ArrayBuffer>): Promise<void> {
    const keys = this.#shelf.keys!;
    let id = await idOf(keys, things);
    const faceBefore = async (): Promise<Face | undefined> => {
      const known = this.#faces.get(id)?.face;
      const data = known ? undefined : (await this.#shelf.read("face", [id])).get(id);
      return known ?? (data && readJson<Face>(data));
    };
    let before = await faceBefore();
    // Someone has changed that one, so it is something else now.
    while (before?.isEdited) {
      id = await idOf(keys, [{ kind: "text", data: new TextEncoder().encode(id) }]);
      before = await faceBefore();
    }
    // The same as before stays in its groups.
    const face = { ...(await faceOf(things, source)), groups: before?.groups ?? [] };
    const iconId = icon.length > 0 ? await idOf(keys, [{ kind: "image", data: icon }]) : "";
    if (iconId !== "" && !this.#put.has(iconId)) {
      await this.#shelf.put("icon", iconId, icon);
      this.#put.add(iconId);
    }
    const body = bodyOf(things);
    const kinds = things.map(({ kind }) => kind);
    const more = { changed: 0, bytes: body.length, isKept: face.groups.length > 0, display: 0, name: "" };
    await this.#shelf.save({ id, at: Date.now(), kinds, icon: iconId, ...more }, face, body);
  }

  /** Keeps everything else about the card. */
  async edit({ face: before, ...clipping }: Card, things: Thing[], face: Face): Promise<void> {
    const { source, groups } = before;
    const kinds = things.map(({ kind }) => kind);
    await this.#shelf.save({ ...clipping, kinds }, { ...face, source, groups, isEdited: true }, bodyOf(things));
    await this.refresh();
  }

  async putInto(card: Card, group: string, isIn: boolean): Promise<void> {
    const others = card.face.groups.filter((id) => id !== group && this.groups.has(id));
    await this.#putInto(card, isIn ? [...others, group] : others);
    await this.refresh();
  }

  async #putInto({ face, ...clipping }: Card, groups: string[]): Promise<void> {
    await this.#shelf.save({ ...clipping, isKept: groups.length > 0 }, { ...face, groups });
  }

  async delete(card: Card): Promise<void> {
    await this.#shelf.delete([card.id]);
    await this.refresh();
  }

  async saveGroup(id: string, group: Group): Promise<void> {
    await this.#shelf.put("group", id, write(group));
    await this.refresh();
  }

  /** The cards stay in the history for a while, if they are in no other one. */
  async deleteGroup(id: string): Promise<void> {
    for (const card of this.cards.filter(({ face }) => face.groups.includes(id))) {
      await this.#putInto(
        card,
        card.face.groups.filter((group) => group !== id && this.groups.has(group)),
      );
    }
    await this.#shelf.deleteGroup(id);
    await this.refresh();
  }

  async clear(): Promise<void> {
    await this.#shelf.clear();
    await this.refresh();
  }
}
