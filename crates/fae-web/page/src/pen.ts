// What people draw with, over the desktop and on the whiteboard. While someone has the pen, the
// desktop gets none of their clicks.

import type { Light, Place, Stroke, Tool } from "./between.ts";

/** Two of them are no pens, but people pick them in the same place. */
type Picked = Tool | "light" | "eraser";

/** What the pen is for. */
export interface Paper {
  draw(stroke: Stroke): void;
  /** Starts a text. */
  write(place: Place): void;
  /** Removes what is there, if this person may. */
  erase(place: Place): void;
  light(light: Omit<Light, "person">): void;
  undo(): void;
  clear(): void;
}

/** Of the desktop's height. */
const RADIUS = { usual: 0.16, least: 0.04, most: 0.5 };

/** How much a step of the wheel changes it. */
const STEP = 1.1;

const NOWHERE = { x: 0, y: 0 };

export class Pen {
  #paper: Paper;
  /** Someone has taken it, or put it down. */
  onChange = (): void => {};
  /** What the others don't have yet. None while the button isn't down. */
  #points: Place[] | undefined;
  #starts = false;
  /** How many drawings this person has begun. */
  #count = 0;
  #isErasing = false;
  #tools = [...document.querySelectorAll<HTMLInputElement>("[name=tool]")];
  /** Where the light is, once it is on. */
  #lit: Place | undefined;
  /** It stays where someone clicked. */
  #isPinned = false;
  #size = RADIUS.usual;
  /** Of the desktop. */
  height = 0;

  constructor(paper: Paper) {
    this.#paper = paper;
    document.querySelector("#done")!.addEventListener("click", () => this.putDown());
    document.querySelector("#undo")!.addEventListener("click", () => paper.undo());
    this.#tools.forEach((tool) => tool.addEventListener("change", () => this.#turnOff()));
  }

  get isUp(): boolean {
    return document.body.classList.contains("drawing");
  }

  get hasText(): boolean {
    return this.#picked === "text";
  }

  get #picked(): Picked {
    return (this.#tools.find(({ checked }) => checked)?.value ?? "pen") as Picked;
  }

  putDown(): void {
    if (this.isUp) {
      this.#take(false);
    }
  }

  /** Without the light, someone who had that gets the pen. */
  take(hasLight: boolean): void {
    const light = this.#tools.find(({ value }) => value === "light")!;
    light.closest("label")!.hidden = !hasLight;
    if (light.checked && !hasLight) {
      this.#tools[0]!.checked = true;
    }
    this.#take(true);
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
      this.shine();
      return;
    }
    if (this.#picked === "text") {
      this.#paper.write(place);
      return;
    }
    if (this.#picked === "eraser") {
      this.#isErasing = true;
    } else {
      this.#points = [];
      this.#starts = true;
      this.#count += 1;
    }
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
            this.shine();
          });
        }
      }
      return;
    }
    if (this.#isErasing) {
      this.#paper.erase(place);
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
    this.#isErasing = false;
  }

  /** The wheel changes how large the light is. Returns whether there is one. */
  turn(steps: number): boolean {
    if (this.#lit) {
      const size = this.#size * STEP ** -steps;
      this.#size = Math.min(RADIUS.most, Math.max(RADIUS.least, size));
      this.shine();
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

  /** Shows the light again, if there is one. */
  shine(): void {
    if (this.#lit) {
      this.#paper.light({ place: this.#lit, radius: Math.round(this.#size * this.height) });
    }
  }

  #turnOff(): void {
    if (this.#lit) {
      this.#lit = undefined;
      this.#paper.light({ place: NOWHERE, radius: 0 });
    }
    this.#isPinned = false;
  }

  #stroke(tool: Tool, points: Place[]): Stroke {
    return { number: this.#count, starts: true, tool, points, text: "", size: 0 };
  }

  /** Draws what someone has written. */
  write(at: Place, text: string, size: number): void {
    this.#count += 1;
    this.#paper.draw({ ...this.#stroke("text", [at]), text, size });
  }

  #send(): void {
    if (this.#points && this.#points.length > 0) {
      this.#paper.draw({ ...this.#stroke(this.#picked as Tool, this.#points), starts: this.#starts });
      this.#points = [];
      this.#starts = false;
    }
  }
}
