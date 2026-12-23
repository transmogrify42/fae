// Drawing over the desktop. While someone has the pen, the desktop gets none of their clicks.

import type { Place } from "./between.ts";

export class Pen {
  #draw = document.querySelector<HTMLButtonElement>("#draw")!;
  #onDraw: (starts: boolean, points: Place[]) => void;
  onClear = (): void => {};
  /** What the others don't have yet. None while the button isn't down. */
  #points: Place[] | undefined;
  #starts = false;

  constructor(onDraw: (starts: boolean, points: Place[]) => void) {
    this.#onDraw = onDraw;
    this.#draw.addEventListener("click", () => this.#take(!this.isUp));
    document.querySelector("#clear")!.addEventListener("click", () => this.onClear());
  }

  get isUp(): boolean {
    return document.body.classList.contains("drawing");
  }

  putDown(): void {
    this.#take(false);
  }

  #take(isUp: boolean): void {
    this.stop();
    document.body.classList.toggle("drawing", isUp);
    this.#draw.textContent = isUp ? "Stop drawing" : "Draw";
    this.#draw.ariaPressed = String(isUp);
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
