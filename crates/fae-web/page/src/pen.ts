// Drawing over the desktop. While someone has the pen, the desktop gets none of their clicks.

import type { Place } from "./between.ts";

export class Pen {
  #onDraw: (starts: boolean, points: Place[]) => void;
  onClear = (): void => {};
  /** Someone has taken it, or put it down. */
  onChange = (): void => {};
  /** What the others don't have yet. None while the button isn't down. */
  #points: Place[] | undefined;
  #starts = false;

  constructor(onDraw: (starts: boolean, points: Place[]) => void) {
    this.#onDraw = onDraw;
    document.querySelector("#draw")!.addEventListener("click", () => this.#take(true));
    document.querySelector("#done")!.addEventListener("click", () => this.putDown());
    document
      .querySelectorAll(".clear")
      .forEach((button) => button.addEventListener("click", () => this.onClear()));
  }

  get isUp(): boolean {
    return document.body.classList.contains("drawing");
  }

  putDown(): void {
    if (this.isUp) {
      this.#take(false);
    }
  }

  #take(isUp: boolean): void {
    this.stop();
    document.body.classList.toggle("drawing", isUp);
    this.onChange();
  }

  start(place: Place): void {
    this.stop();
    this.#points = [];
    this.#starts = true;
    this.move(place);
  }

  move(place: Place): void {
    if (this.#points?.push(place) === 1) {
      // All until the next picture on the screen go together.
      requestAnimationFrame(() => this.#send());
    }
  }

  stop(): void {
    this.#send();
    this.#points = undefined;
  }

  #send(): void {
    if (this.#points && this.#points.length > 0) {
      this.#onDraw(this.#starts, this.#points);
      this.#points = [];
      this.#starts = false;
    }
  }
}
