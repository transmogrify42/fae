// What people show each other over the desktop: where they point, and what they draw. The
// desktop itself never sees it.

import type { Light, Line, Look, Person, Place, Shown, Tool } from "./between.ts";
import { outline } from "./shapes.ts";

/** How long a pointer stays after it has moved. */
const POINTING = 5000;

type Pointer = { mark: HTMLElement; label: HTMLElement; at: Place; hiding?: number };

export const SVG = "http://www.w3.org/2000/svg";

/** Everyone has one of eight colors, by their number. The native client has the same. */
export function colorOf(person: bigint): string {
  return `var(--person-${person % 8n})`;
}

/** The line, and below it often a white one, which shows on any color. */
type Drawn = { person: bigint; tool: Tool; points: Place[]; paths: SVGPathElement[] };

export class Overlay {
  #all = document.querySelector("figure")!;
  #drawing = document.createElementNS(SVG, "svg");
  #lines: Drawn[] = [];
  /** The dark around what someone shows. */
  #dark = document.createElement("div");
  #light: Light | undefined;
  #pointers = new Map<bigint, Pointer>();
  #people: Person[] = [];
  #desktop = { width: 1, height: 1 };

  constructor() {
    this.#all.append(this.#dark, this.#drawing);
  }

  /** Puts it over the desktop, wherever that is. */
  place(over: HTMLElement, desktop: { width: number; height: number }): void {
    const { left, top, width, height } = over.style;
    Object.assign(this.#all.style, { left, top, width, height });
    this.#desktop = desktop;
    this.#drawing.setAttribute("viewBox", `0 0 ${desktop.width} ${desktop.height}`);
    this.#pointers.forEach((pointer) => this.#put(pointer));
    this.light(this.#light);
  }

  setPeople(people: Person[]): void {
    this.#people = people;
    for (const [person, { mark, label }] of this.#pointers) {
      const found = people.find(({ number }) => number === person);
      if (found) {
        label.textContent = found.name;
      } else {
        mark.remove();
        this.#pointers.delete(person);
      }
    }
    if (people.length < 2) {
      this.clear(0n);
      this.light(undefined);
    }
    this.#offerClearing();
  }

  show({ cleared, undone, lines, pointers, light }: Shown): void {
    cleared.forEach((whose) => this.clear(whose));
    undone.forEach((person) => this.undo(person));
    lines.forEach((line) => this.draw(line));
    pointers.forEach(({ person, place, look }) => this.#point(person, place, look));
    if (light) {
      this.light(light);
    }
  }

  light(light: Light | undefined): void {
    this.#light = light;
    const isOn = light !== undefined && light.radius > 0;
    // Where it was stays while it fades.
    if (isOn) {
      const { style } = this.#dark;
      style.setProperty("--x", `${((light.place.x + 0.5) / this.#desktop.width) * 100}%`);
      style.setProperty("--y", `${((light.place.y + 0.5) / this.#desktop.height) * 100}%`);
      const scale = this.#all.clientHeight / this.#desktop.height;
      style.setProperty("--radius", `${light.radius * scale}px`);
    }
    this.#dark.classList.toggle("on", isOn);
  }

  /** Whether this person has drawn something that is still there. */
  hasLines(person: bigint): boolean {
    return this.#lines.some((line) => line.person === person);
  }

  /** Removes someone's last one. */
  undo(person: bigint): void {
    const last = this.#lines.findLastIndex((line) => line.person === person);
    if (last >= 0) {
      this.#lines.splice(last, 1).forEach(({ paths }) => paths.forEach((path) => path.remove()));
      this.#offerClearing();
    }
  }

  /** Zero is for everyone's. */
  clear(whose: bigint): void {
    const isGone = ({ person }: Drawn): boolean => whose === 0n || person === whose;
    this.#lines.filter(isGone).forEach(({ paths }) => paths.forEach((path) => path.remove()));
    this.#lines = this.#lines.filter((drawn) => !isGone(drawn));
    this.#offerClearing();
  }

  /** Only while there is something that this person may clear. The owner may clear everything. */
  #offerClearing(): void {
    const you = this.#people.find(({ isYou }) => isYou);
    const may = ({ person }: Drawn): boolean => you?.access === "owner" || person === you?.number;
    const canClear = this.#lines.some(may);
    document
      .querySelectorAll<HTMLElement>(".clear")
      .forEach((button) => (button.hidden = !canClear));
    const undo = document.querySelector<HTMLButtonElement>("#undo")!;
    undo.disabled = !you || !this.hasLines(you.number);
  }

  draw({ person, starts, tool, points }: Line): void {
    let last = this.#lines.findLast((drawn) => drawn.person === person);
    if (starts || !last) {
      const paths = (tool === "marker" ? ["marker"] : ["edge", "line"]).map((kind) => {
        const path = document.createElementNS(SVG, "path");
        path.classList.add(kind);
        path.style.setProperty("--color", colorOf(person));
        return path;
      });
      this.#drawing.append(...paths);
      last = { person, tool, points: [], paths };
      this.#lines.push(last);
      this.#offerClearing();
    }
    // In the middle of the pixel.
    last.points.push(...points.map(({ x, y }) => ({ x: x + 0.5, y: y + 0.5 })));
    const lines = outline(last.tool, last.points).map((line) =>
      line.map(({ x, y }, i) => `${i === 0 ? "M" : "L"}${x.toFixed(1)} ${y.toFixed(1)}`).join(""),
    );
    last.paths.forEach((path) => path.setAttribute("d", lines.join("")));
  }

  #point(person: bigint, at: Place, look: Look): void {
    let pointer = this.#pointers.get(person);
    if (!pointer) {
      const label = document.createElement("span");
      label.textContent = this.#people.find(({ number }) => number === person)?.name ?? "";
      const mark = document.createElement("div");
      mark.style.setProperty("--color", colorOf(person));
      mark.append(label);
      pointer = { mark, label, at };
      this.#pointers.set(person, pointer);
    }
    const { mark } = pointer;
    mark.className = `pointer ${look}`;
    pointer.at = at;
    this.#put(pointer);
    this.#all.append(mark);
    clearTimeout(pointer.hiding);
    pointer.hiding = setTimeout(() => mark.remove(), POINTING);
  }

  #put({ mark, at: { x, y } }: Pointer): void {
    mark.style.left = `${(x / this.#desktop.width) * 100}%`;
    mark.style.top = `${(y / this.#desktop.height) * 100}%`;
  }
}
