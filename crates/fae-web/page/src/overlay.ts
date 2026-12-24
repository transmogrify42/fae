// What people show each other over the desktop or on the whiteboard: where they point, and what
// they draw. The desktop itself never sees it.

import type { Light, Line, Look, Mark, Person, Place, Shown, Tool } from "./between.ts";
import { BASE, hits, LINE, outline } from "./shapes.ts";

/** How long a pointer stays after it has moved. */
const POINTING = 5000;

type Pointer = { mark: HTMLElement; label: HTMLElement; at: Place; hiding?: number };

export const SVG = "http://www.w3.org/2000/svg";

/** Everyone has one of eight colors, by their number. The native client has the same. */
export function colorOf(person: bigint): string {
  return `var(--person-${person % 8n})`;
}

/** What a text looks like, wherever it is. */
const font = (size: number): string => `600 ${size}px atkinson, system-ui, sans-serif`;

let ruler: CanvasRenderingContext2D | undefined;

/** How wide a line of text is. */
export function measure(text: string, size: number): number {
  ruler ??= document.createElement("canvas").getContext("2d")!;
  ruler.font = font(size);
  return ruler.measureText(text).width;
}

/** In a picture of the whiteboard, as on the page. */
const THICKNESS = { line: 4, marker: 24 };

type Drawn = Mark & {
  tool: Tool;
  points: Place[];
  text: string[];
  size: number;
  /** What the tool makes of the points. */
  lines: Place[][];
  /** For a line these are itself, and below it often a white one, which shows on any color. */
  parts: SVGElement[];
};

export class Overlay {
  #all: HTMLElement;
  /** Whether everything stays when nobody else is there. */
  #stays: boolean;
  /** Something has been drawn, or is gone. */
  onChange = (): void => {};
  #drawing = document.createElementNS(SVG, "svg");
  #lines: Drawn[] = [];
  /** The dark around what someone shows. */
  #dark = document.createElement("div");
  #light: Light | undefined;
  #pointers = new Map<bigint, Pointer>();
  #people: Person[] = [];
  #desktop = { width: 1, height: 1 };

  constructor(all: HTMLElement, stays: boolean) {
    this.#all = all;
    this.#stays = stays;
    this.#all.append(this.#dark, this.#drawing);
  }

  /** What it covers has this size in pixels, and is this large in the window. */
  place(style: Partial<CSSStyleDeclaration>, desktop: { width: number; height: number }): void {
    const { left, top, width, height } = style;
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
    if (people.length < 2 && !this.#stays) {
      this.clear(0n);
      this.light(undefined);
    }
    this.onChange();
  }

  show({ cleared, undone, erased, lines, pointers, light }: Shown): void {
    cleared.forEach((whose) => this.clear(whose));
    undone.forEach((person) => this.undo(person));
    erased.forEach((mark) => this.erase(mark));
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

  #remove(isGone: (drawn: Drawn) => boolean): void {
    const gone = this.#lines.filter(isGone);
    if (gone.length > 0) {
      gone.forEach(({ parts }) => parts.forEach((part) => part.remove()));
      this.#lines = this.#lines.filter((drawn) => !gone.includes(drawn));
      this.onChange();
    }
  }

  /** Removes someone's last one. */
  undo(person: bigint): void {
    const last = this.#lines.findLast((line) => line.person === person);
    this.#remove((drawn) => drawn === last);
  }

  /** Zero is for everyone's. */
  clear(whose: bigint): void {
    this.#remove(({ person }) => whose === 0n || person === whose);
  }

  erase(mark: Mark): void {
    this.#remove(({ person, number }) => person === mark.person && number === mark.number);
  }

  /** The uppermost drawing there, of this person or of anyone. */
  find(place: Place, whose?: bigint): Mark | undefined {
    const found = this.#lines.findLast(
      (drawn) => (whose === undefined || drawn.person === whose) && isAt(drawn, place),
    );
    return found && { person: found.person, number: found.number };
  }

  /** Whether the owner, who can clear everything, or someone else has something to clear. */
  canClear(isOwner: boolean, you: bigint): boolean {
    return isOwner ? this.#lines.length > 0 : this.hasLines(you);
  }

  draw({ person, number, starts, tool, points, text, size }: Line): void {
    let drawn = this.#lines.findLast((one) => one.person === person && one.number === number);
    if (!drawn) {
      // Someone may have erased it while the rest was on its way.
      if (!starts) {
        return;
      }
      drawn = { person, number, tool, points: [], text: text.split("\n"), size, lines: [], parts: [] };
      drawn.parts = begin(drawn);
      drawn.parts.forEach((part) => part.style.setProperty("--color", colorOf(person)));
      this.#drawing.append(...drawn.parts);
      this.#lines.push(drawn);
      this.onChange();
    }
    // In the middle of the pixel.
    drawn.points.push(...points.map(({ x, y }) => ({ x: x + 0.5, y: y + 0.5 })));
    drawn.lines = outline(drawn.tool, drawn.points);
    if (tool === "text") {
      rows(drawn).forEach(({ x, y }, i) => {
        const row = drawn.parts[0]!.children[i]!;
        row.setAttribute("x", String(x));
        row.setAttribute("y", String(y));
      });
    } else {
      drawn.parts.forEach((path) => path.setAttribute("d", route(drawn)));
    }
  }

  /** Where someone who writes without a mouse goes on: below everything else. */
  free(): Place {
    const ends = this.#lines.flatMap(({ points, text, size }) =>
      points.map(({ y }) => y + text.length * LINE * size),
    );
    return { x: 80, y: Math.round(Math.max(60, ...ends)) + 40 };
  }

  /** Makes a picture of all that is drawn. */
  paint(context: CanvasRenderingContext2D): void {
    const colors = getComputedStyle(document.documentElement);
    context.lineCap = context.lineJoin = "round";
    for (const drawn of this.#lines) {
      const color = colors.getPropertyValue(`--person-${drawn.person % 8n}`);
      context.fillStyle = context.strokeStyle = color;
      const isMarker = drawn.tool === "marker";
      context.globalAlpha = isMarker ? 0.35 : 1;
      context.lineWidth = isMarker ? THICKNESS.marker : THICKNESS.line;
      context.font = font(drawn.size);
      if (drawn.tool === "text") {
        rows(drawn).forEach(({ x, y }, i) => context.fillText(drawn.text[i]!, x, y));
      } else {
        context.stroke(new Path2D(route(drawn)));
      }
    }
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

/** The parts of a drawing, without their places. */
function begin({ tool, text, size }: Drawn): SVGElement[] {
  if (tool !== "text") {
    return (tool === "marker" ? ["marker"] : ["edge", "line"]).map((kind) => {
      const path = document.createElementNS(SVG, "path");
      path.classList.add(kind);
      return path;
    });
  }
  const written = document.createElementNS(SVG, "text");
  written.style.font = font(size);
  for (const line of text) {
    const row = document.createElementNS(SVG, "tspan");
    row.textContent = line;
    written.append(row);
  }
  return [written];
}

/** Where the lines of a text stand. */
function rows({ points, text, size }: Drawn): Place[] {
  const { x, y } = points[0] ?? { x: 0, y: 0 };
  return text.map((_, i) => ({ x, y: y + (i * LINE + BASE) * size }));
}

function route({ lines }: Drawn): string {
  const steps = lines.map((line) =>
    line.map(({ x, y }, i) => `${i === 0 ? "M" : "L"}${x.toFixed(1)} ${y.toFixed(1)}`).join(""),
  );
  return steps.join("");
}

function isAt({ tool, points, text, size, lines }: Drawn, place: Place): boolean {
  if (tool !== "text") {
    return hits(lines, place);
  }
  const [x, y] = [place.x - points[0]!.x, place.y - points[0]!.y];
  const width = Math.max(...text.map((line) => measure(line, size)));
  return x >= 0 && y >= 0 && x <= width && y <= text.length * LINE * size;
}
