// Showing the others something over the desktop. While someone has the pen, the desktop gets none
// of their clicks.

import type { Light, Place, Tool } from "./between.ts";

/** What lights up a circle is no pen, but people pick it in the same place. */
type Picked = Tool | "light";

/** Of the desktop's height. */
const RADIUS = { usual: 0.16, least: 0.04, most: 0.5 };

/** How much a step of the wheel changes it. */
const STEP = 1.1;

const NOWHERE = { x: 0, y: 0 };

export class Pen {
  #onDraw: (starts: boolean, tool: Tool, points: Place[]) => void;
  #onLight: (light: Omit<Light, "person">) => void;
  onClear = (): void => {};
  onUndo = (): void => {};
  /** Someone has taken it, or put it down. */
  onChange = (): void => {};
  /** What the others don't have yet. None while the button isn't down. */
  #points: Place[] | undefined;
  #starts = false;
  #tools = [...document.querySelectorAll<HTMLInputElement>("[name=tool]")];
  /** Where the light is, once it is on. */
  #lit: Place | undefined;
  /** It stays where someone clicked. */
  #isPinned = false;
  #size = RADIUS.usual;
  /** Of the desktop. */
  height = 0;

  constructor(
    onDraw: (starts: boolean, tool: Tool, points: Place[]) => void,
    onLight: (light: Omit<Light, "person">) => void,
  ) {
    this.#onDraw = onDraw;
    this.#onLight = onLight;
    document.querySelector("#draw")!.addEventListener("click", () => this.#take(true));
    document.querySelector("#done")!.addEventListener("click", () => this.putDown());
    document.querySelector("#undo")!.addEventListener("click", () => this.onUndo());
    document.querySelectorAll(".clear").forEach((button) =>
      button.addEventListener("click", () => {
        this.onClear();
        // It goes out with the drawings.
        this.#shine();
      }),
    );
    this.#tools.forEach((tool) => tool.addEventListener("change", () => this.#turnOff()));
  }

  get isUp(): boolean {
    return document.body.classList.contains("drawing");
  }

  get #picked(): Picked {
    return (this.#tools.find(({ checked }) => checked)?.value ?? "pen") as Picked;
  }

  putDown(): void {
    if (this.isUp) {
      this.#take(false);
    }
  }

  #take(isUp: boolean): void {
    this.stop();
    this.#turnOff();
    document.body.classList.toggle("drawing", isUp);
    this.onChange();
  }

  start(place: Place): void {
    this.stop();
    if (this.#picked === "light") {
      this.#isPinned = !this.#isPinned;
      this.#lit = place;
      this.#shine();
      return;
    }
    this.#points = [];
    this.#starts = true;
    this.move(place);
  }

  move(place: Place): void {
    if (this.#picked === "light") {
      if (!this.#isPinned) {
        const isWaiting = this.#lit !== undefined && this.#isShining;
        this.#lit = place;
        if (!isWaiting) {
          this.#isShining = true;
          requestAnimationFrame(() => {
            this.#isShining = false;
            this.#shine();
          });
        }
      }
      return;
    }
    if (this.#points?.push(place) === 1) {
      // All until the next picture on the screen go together.
      requestAnimationFrame(() => this.#send());
    }
  }

  /** It will send where the light is with the next picture on the screen. */
  #isShining = false;

  stop(): void {
    this.#send();
    this.#points = undefined;
  }

  /** The wheel changes how large the light is. Returns whether there is one. */
  turn(steps: number): boolean {
    if (this.#lit) {
      const size = this.#size * STEP ** -steps;
      this.#size = Math.min(RADIUS.most, Math.max(RADIUS.least, size));
      this.#shine();
    }
    return this.#lit !== undefined;
  }

  /** Someone else has the light now, or the owner has turned it off. */
  loseLight(): void {
    if (this.#picked === "light") {
      this.#lit = undefined;
      this.#isPinned = false;
      this.#tools[0]!.checked = true;
    }
  }

  #shine(): void {
    if (this.#lit) {
      this.#onLight({ place: this.#lit, radius: Math.round(this.#size * this.height) });
    }
  }

  #turnOff(): void {
    if (this.#lit) {
      this.#lit = undefined;
      this.#onLight({ place: NOWHERE, radius: 0 });
    }
    this.#isPinned = false;
  }

  #send(): void {
    if (this.#points && this.#points.length > 0) {
      this.#onDraw(this.#starts, this.#picked as Tool, this.#points);
      this.#points = [];
      this.#starts = false;
    }
  }
}
