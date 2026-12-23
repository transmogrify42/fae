// Finds out what the keys of this person's keyboard type. No browser says which layout it is.
// Some say what each key types by itself, and all what a key has typed once it is pressed.

import type { Character } from "./between.ts";
import { KEYS } from "./keys.ts";

const SHIFT = 1;
const ALT_GR = 2;

/** The characters that dead keys add, as Unicode has them for that, by what stands for them. */
const DEAD: Readonly<Record<string, number>> = {
  "`": 0x300,
  "´": 0x301,
  "'": 0x301,
  "^": 0x302,
  "~": 0x303,
  "¯": 0x304,
  "˘": 0x306,
  "˙": 0x307,
  "¨": 0x308,
  '"': 0x308,
  "°": 0x30a,
  "˚": 0x30a,
  "˝": 0x30b,
  "ˇ": 0x30c,
  "¸": 0x327,
  "˛": 0x328,
};

/** The only character in this, or none if it has another number of them. */
function single(text: string): number | undefined {
  const code = text.codePointAt(0);
  return code !== undefined && String.fromCodePoint(code) === text ? code : undefined;
}

export class Layout {
  /** What the desktop has heard, by key and level. */
  #told = new Map<string, number>();
  /** What the keys type by themselves, if the browser says so. */
  #plain: ReadonlyMap<string, string> = new Map();
  #isMac: boolean;

  constructor(isMac: boolean) {
    this.#isMac = isMac;
  }

  /** Forgets what the desktop has heard. Another person could have told it something else. */
  startOver(): void {
    this.#told.clear();
  }

  /** Returns what is known before any key is pressed. */
  setPlain(plain: ReadonlyMap<string, string>): Character[] {
    this.#plain = plain;
    const result: (Character | undefined)[] = [];
    for (const [name, text] of plain) {
      result.push(this.#learn(name, 0, single(text)));
      const large = text.toUpperCase();
      if (large !== text) {
        result.push(this.#learn(name, SHIFT, single(large)));
      }
    }
    return result.filter((character) => character !== undefined);
  }

  /** Returns what the desktop has to know before it gets this key, if anything. */
  pressed(event: KeyboardEvent): Character | undefined {
    const { code, key } = event;
    if (code === "AltRight" && (key === "AltGraph" || this.#isMac)) {
      return this.#learn(code, 0, 0);
    }
    // These change what a key types in ways that differ between layouts.
    if (event.getModifierState("CapsLock") || event.metaKey || code.startsWith("Numpad")) {
      return undefined;
    }
    const hasAltGr = event.getModifierState("AltGraph") || (this.#isMac && event.altKey);
    const level = (event.shiftKey ? SHIFT : 0) + (hasAltGr ? ALT_GR : 0);
    if (key === "Dead") {
      // It doesn't say which one.
      return level === 0 ? this.#learn(code, 0, DEAD[this.#plain.get(code) ?? ""]) : undefined;
    }
    return this.#learn(code, level, single(key));
  }

  #learn(name: string, level: number, character: number | undefined): Character | undefined {
    const code = KEYS[name];
    const place = `${name} ${level}`;
    if (code === undefined || character === undefined || this.#told.get(place) === character) {
      return undefined;
    }
    this.#told.set(place, character);
    return { code, level, character };
  }
}
