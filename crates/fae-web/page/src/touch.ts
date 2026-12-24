// Fingers and pens over the desktop. Programs there get them as what they are.

import type { Finger, Place, Stylus } from "./between.ts";

/** What the browser says in `buttons` while each part of a pen is pressed. */
const PRESSED = { tip: 1, first: 2, second: 4, eraser: 32 };

/** What this is about, besides where it is. */
type What = Pick<
  PointerEvent,
  "pointerId" | "buttons" | "pressure" | "tiltX" | "tiltY" | "twist"
>;

/** Gives each finger the lowest number that is free. */
export class Fingers {
  #numbers = new Map<number, number>();

  /** Undefined for one that didn't start over the desktop. */
  get({ pointerId }: What, { x, y }: Place, starts: boolean): Finger | undefined {
    if (starts) {
      const used = new Set(this.#numbers.values());
      let free = 0;
      while (used.has(free)) {
        free += 1;
      }
      this.#numbers.set(pointerId, free);
    }
    const number = this.#numbers.get(pointerId);
    return number === undefined ? undefined : { does: "finger", number, x, y, down: true };
  }

  /** It is up. */
  forget({ pointerId }: What): void {
    this.#numbers.delete(pointerId);
  }
}

export function stylus(what: What, { x, y }: Place): Stylus {
  const has = (part: number): boolean => (what.buttons & part) !== 0;
  return {
    does: "stylus",
    x,
    y,
    pressure: what.pressure,
    tiltX: what.tiltX,
    tiltY: what.tiltY,
    rotation: what.twist,
    near: true,
    down: has(PRESSED.tip) || has(PRESSED.eraser),
    eraser: has(PRESSED.eraser),
    buttons: (has(PRESSED.first) ? 1 : 0) | (has(PRESSED.second) ? 2 : 0),
  };
}
