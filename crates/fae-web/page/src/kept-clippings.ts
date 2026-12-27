// A history that stays in this browser, and what this browser remembers about histories elsewhere.
// Everything is encrypted with keys that the browser keeps and doesn't give to pages.

import { type Clipping, type Shelf, write } from "./clippings.ts";
import type { Face } from "./face.ts";
import { type Device, type Keys, keysOf, makeDevice, open, type Piece, seal } from "./sealing.ts";

type Bytes = Uint8Array<ArrayBuffer>;

/** The same limits as in `shelf.rs`. */
const MOST = 1000;
const MOST_BYTES = 512 << 20;
const DAY = 24 * 60 * 60 * 1000;

const PIECES = ["face", "body", "icon", "group"] as const;

export type Settings = { isOn: boolean; days: number };

function whenDone<Result>(request: IDBRequest<Result>): Promise<Result> {
  return new Promise((take, fail) => {
    request.onsuccess = () => take(request.result);
    request.onerror = () => fail(new Error("This browser can't keep a history", { cause: request.error }));
  });
}

let database: Promise<IDBDatabase> | undefined;

function openDatabase(): Promise<IDBDatabase> {
  if (!database) {
    const request = indexedDB.open("fae-clipboard", 1);
    request.onupgradeneeded = () => {
      for (const name of [...PIECES, "about", "clipping"]) {
        request.result.createObjectStore(name);
      }
    };
    database = whenDone(request);
    database.catch(() => (database = undefined));
  }
  return database;
}

/** Does it all, or nothing. */
async function change(names: string[], act: (store: (name: string) => IDBObjectStore) => void): Promise<void> {
  const transaction = (await openDatabase()).transaction(names, "readwrite");
  act((name) => transaction.objectStore(name));
  await new Promise<void>((take, fail) => {
    transaction.oncomplete = () => take();
    transaction.onabort = () => fail(new Error("This browser has no more room for the history", { cause: transaction.error }));
  });
}

async function look<What>(name: string, act: (store: IDBObjectStore) => IDBRequest<What>): Promise<What> {
  return whenDone(act((await openDatabase()).transaction(name).objectStore(name)));
}

/** Makes it the first time. Two tabs that do that at once get the same one. */
async function once<What>(name: string, make: () => Promise<What>): Promise<What> {
  const known = (await look("about", (store) => store.get(name))) as What | undefined;
  if (known) {
    return known;
  }
  const made = await make();
  await change(["about"], (store) => {
    const about = store("about");
    const found = about.get(name);
    found.onsuccess = () => found.result ?? about.put(made, name);
  });
  return (await look("about", (store) => store.get(name))) as What;
}

/** The key with which this browser opens sealed histories. */
export const deviceOfBrowser = (): Promise<Device> => once("device", makeDevice);

export class BrowserShelf implements Shelf {
  keys: Keys;
  settings: Settings;

  private constructor(keys: Keys, settings: Settings) {
    this.keys = keys;
    this.settings = settings;
  }

  static async open(): Promise<BrowserShelf> {
    const keys = await once("keys", () => keysOf(crypto.getRandomValues(new Uint8Array(32))));
    const settings = await once("settings", () => Promise.resolve({ isOn: true, days: 30 }));
    return new BrowserShelf(keys, settings);
  }

  async set(settings: Settings): Promise<void> {
    this.settings = settings;
    await change(["about"], (store) => store("about").put(settings, "settings"));
    await this.#tidy();
  }

  async #all(): Promise<Clipping[]> {
    const all = (await look("clipping", (store) => store.getAll())) as Clipping[];
    return all.sort((one, other) => other.at - one.at);
  }

  async list(): Promise<{ clippings: Clipping[]; groups: string[] }> {
    const oldest = Date.now() - this.settings.days * DAY;
    const clippings = (await this.#all()).filter(({ isKept, at }) => isKept || at >= oldest);
    return { clippings, groups: (await look("group", (store) => store.getAllKeys())) as string[] };
  }

  async read(piece: Piece, ids: string[]): Promise<Map<string, Bytes>> {
    const found = new Map<string, Bytes>();
    for (const id of ids) {
      const sealed = (await look(piece, (store) => store.get(id))) as Bytes | undefined;
      const data = sealed && (await open(this.keys, piece, id, sealed));
      if (data) {
        found.set(id, data);
      }
    }
    return found;
  }

  async save(clipping: Clipping, face: Face, body?: Bytes): Promise<void> {
    const { id } = clipping;
    const sealed = { face: await seal(this.keys, "face", id, write(face)), body: body && (await seal(this.keys, "body", id, body)) };
    const changed = Math.max(Date.now(), clipping.changed + 1);
    await change(["clipping", "face", "body"], (store) => {
      store("clipping").put({ ...clipping, changed, bytes: body?.length ?? clipping.bytes }, id);
      store("face").put(sealed.face, id);
      if (sealed.body) {
        store("body").put(sealed.body, id);
      }
    });
    await this.#tidy();
  }

  async put(piece: "icon" | "group", id: string, data: Bytes): Promise<void> {
    const sealed = await seal(this.keys, piece, id, data);
    await change([piece], (store) => store(piece).put(sealed, id));
  }

  async delete(ids: string[]): Promise<void> {
    await change(["clipping", "face", "body"], (store) => {
      for (const id of ids) {
        store("clipping").delete(id);
        store("face").delete(id);
        store("body").delete(id);
      }
    });
  }

  async deleteGroup(id: string): Promise<void> {
    await change(["group"], (store) => store("group").delete(id));
  }

  async clear(): Promise<void> {
    await this.delete((await this.#all()).filter(({ isKept }) => !isKept).map(({ id }) => id));
    await this.#tidy();
  }

  /** What is too old goes, and the oldest if there is too much. What is in a group stays. */
  async #tidy(): Promise<void> {
    const oldest = Date.now() - this.settings.days * DAY;
    const all = await this.#all();
    const kept = all.filter(({ isKept }) => isKept);
    let count = kept.length;
    let bytes = kept.reduce((sum, one) => sum + one.bytes, 0);
    const gone = all.filter((one) => {
      if (one.isKept) {
        return false;
      }
      count += 1;
      bytes += one.bytes;
      return one.at < oldest || count > MOST || bytes > MOST_BYTES;
    });
    if (gone.length > 0) {
      await this.delete(gone.map(({ id }) => id));
    }
    const used = new Set(all.filter((one) => !gone.includes(one)).map(({ icon }) => icon));
    const icons = (await look("icon", (store) => store.getAllKeys())) as string[];
    const unused = icons.filter((id) => !used.has(id));
    if (unused.length > 0) {
      await change(["icon"], (store) => unused.forEach((id) => store("icon").delete(id)));
    }
  }
}
