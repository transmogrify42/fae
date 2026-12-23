// Drawing over the desktop. While someone has the pen, the desktop gets none of their clicks.

import type { Place } from "./between.ts";

export class Pen {
  /** Shows that someone has it, and how to put it down. */
  #bar = document.querySelector("nav")!;
  #onDraw: (starts: boolean, points: Place[]) => void;
  onTake = (): void => {};
  onClear = (): void => {};
  /** What the others don't have yet. None while the button isn't down. */
  #points: Place[] | undefined;
  #starts = false;

  constructor(onDraw: (starts: boolean, points: Place[]) => void) {
    this.#onDraw = onDraw;
    document.querySelector("#draw")!.addEventListener("click", () => {
      this.#take(true);
      this.onTake();
    });
    document.querySelector("#stop")!.addEventListener("click", () => this.putDown());
    document
      .querySelectorAll(".clear")
      .forEach((button) => button.addEventListener("click", () => this.onClear()));
  }

  get isUp(): boolean {
    return document.body.classList.contains("drawing");
  }

  has(target: EventTarget | null): boolean {
    return target instanceof Node && this.#bar.contains(target);
  }

  putDown(): void {
    this.#take(false);
  }

  #take(isUp: boolean): void {
    this.stop();
    document.body.classList.toggle("drawing", isUp);
    this.#bar.hidden = !isUp;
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
