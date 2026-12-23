// What people show each other over the desktop: where they point, and what they draw. The
// desktop itself never sees it.

import type { Line, Person, Place, Shown } from "./between.ts";

/** How long a pointer stays after it has moved. */
const POINTING = 5000;

type Pointer = { label: HTMLElement; at: Place; hiding?: number };

export const SVG = "http://www.w3.org/2000/svg";

/** Everyone has one of eight colors, by their number. The native client has the same. */
export function colorOf(person: bigint): string {
  return `var(--person-${person % 8n})`;
}

/** The same line twice: a white edge, which shows on any color, and the line on it. */
type Drawn = { person: bigint; both: SVGPolylineElement[] };

export class Overlay {
  #all = document.querySelector("figure")!;
  #drawing = document.createElementNS(SVG, "svg");
  #lines: Drawn[] = [];
  #pointers = new Map<bigint, Pointer>();
  #people: Person[] = [];
  #desktop = { width: 1, height: 1 };

  constructor() {
    this.#all.append(this.#drawing);
  }

  /** Puts it over the desktop, wherever that is. */
  place(over: HTMLElement, desktop: { width: number; height: number }): void {
    const { left, top, width, height } = over.style;
    Object.assign(this.#all.style, { left, top, width, height });
    this.#desktop = desktop;
    this.#drawing.setAttribute("viewBox", `0 0 ${desktop.width} ${desktop.height}`);
    this.#pointers.forEach((pointer) => this.#put(pointer));
  }

  setPeople(people: Person[]): void {
    this.#people = people;
    for (const [person, { label }] of this.#pointers) {
      const found = people.find(({ number }) => number === person);
      if (found) {
        label.textContent = found.name;
      } else {
        label.remove();
        this.#pointers.delete(person);
      }
    }
    if (people.length < 2) {
      this.clear(0n);
    }
    this.#offerClearing();
  }

  show({ cleared, lines, pointers }: Shown): void {
    cleared.forEach((whose) => this.clear(whose));
    lines.forEach((line) => this.draw(line));
    pointers.forEach(({ person, place }) => this.#point(person, place));
  }

  /** Zero is for everyone's. */
  clear(whose: bigint): void {
    const isGone = ({ person }: Drawn): boolean => whose === 0n || person === whose;
    this.#lines.filter(isGone).forEach(({ both }) => both.forEach((line) => line.remove()));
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
  }

  draw({ person, starts, points }: Line): void {
    let last = this.#lines.findLast((drawn) => drawn.person === person);
    if (starts || !last) {
      const both = ["#fff", colorOf(person)].map((color) => {
        const line = document.createElementNS(SVG, "polyline");
        line.style.stroke = color;
        return line;
      });
      this.#drawing.append(...both);
      last = { person, both };
      this.#lines.push(last);
      this.#offerClearing();
    }
    for (const { x, y } of points) {
      for (const line of last.both) {
        const point = this.#drawing.createSVGPoint();
        // In the middle of the pixel.
        point.x = x + 0.5;
        point.y = y + 0.5;
        line.points.appendItem(point);
      }
    }
  }

  #point(person: bigint, at: Place): void {
    let pointer = this.#pointers.get(person);
    if (!pointer) {
      const label = document.createElement("span");
      label.textContent = this.#people.find(({ number }) => number === person)?.name ?? "";
      label.style.background = colorOf(person);
      pointer = { label, at };
      this.#pointers.set(person, pointer);
    }
    const { label } = pointer;
    pointer.at = at;
    this.#put(pointer);
    this.#all.append(label);
    clearTimeout(pointer.hiding);
    pointer.hiding = setTimeout(() => label.remove(), POINTING);
  }

  #put({ label, at: { x, y } }: Pointer): void {
    label.style.left = `${(x / this.#desktop.width) * 100}%`;
    label.style.top = `${(y / this.#desktop.height) * 100}%`;
  }
}
