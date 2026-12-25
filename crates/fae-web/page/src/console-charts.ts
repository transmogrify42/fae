// The charts of the console. Their numbers are all in the text beside them, or what the pointer or the
// arrow keys show.

import { percent, several } from "./console-text.ts";

export type Measure = "processor" | "memory" | "graphics" | "encoder";
type About = Record<Measure | "desktops" | "people", number | null>;

export type Point = { time: number; servers: Record<string, About> };
export type Period = { from: number; to: number; step: number; points: Point[] };

const SVG = "http://www.w3.org/2000/svg";

/** Below the charts, for the times. */
const TIMES = 28;

function draw(
  parent: Element,
  name: string,
  attributes: Record<string, string | number>,
  text?: string,
): SVGElement {
  const element = document.createElementNS(SVG, name);
  for (const [key, value] of Object.entries(attributes)) {
    element.setAttribute(key, String(value));
  }
  if (text !== undefined) {
    element.textContent = text;
  }
  parent.append(element);
  return element;
}

/** A round number at or above this. */
export function roundUp(most: number): number {
  const size = 10 ** Math.floor(Math.log10(Math.max(most, 1)));
  const step = [1, 2, 4, 5, 10].find((step) => step * size >= most)!;
  return Math.max(step * size, 4);
}

export function total(point: Point, what: "desktops" | "people"): number {
  return Object.values(point.servers).reduce((sum, server) => sum + (server[what] ?? 0), 0);
}

/** What someone points at. */
type Tip = (index: number) => { x: number; rows: [string, string][] } | undefined;

/** A figure that is drawn again for each size of the window. */
export class Chart {
  #figure: HTMLElement;
  #period?: Period;
  #paint: (svg: SVGSVGElement, period: Period, width: number) => Tip;
  #tip?: Tip;
  #index?: number;
  #width = 0;

  constructor(
    figure: HTMLElement,
    label: string,
    paint: (svg: SVGSVGElement, period: Period, width: number) => Tip,
  ) {
    this.#figure = figure;
    this.#paint = paint;
    figure.tabIndex = 0;
    figure.role = "img";
    figure.ariaLabel = label;
    new ResizeObserver(([entry]) => {
      const width = Math.round(entry!.contentRect.width);
      if (width > 0 && width !== this.#width) {
        this.#width = width;
        this.#draw();
      }
    }).observe(figure);
    figure.addEventListener("pointermove", ({ clientX }) => {
      this.#point(this.#nearest(clientX - figure.getBoundingClientRect().left));
    });
    figure.addEventListener("pointerleave", () => this.#point(undefined));
    figure.addEventListener("blur", () => this.#point(undefined));
    figure.addEventListener("keydown", (event) => {
      const last = (this.#period?.points.length ?? 0) - 1;
      const now = this.#index ?? last + 1;
      const next = { ArrowLeft: now - 1, ArrowRight: now + 1, Home: 0, End: last }[event.key];
      if (next !== undefined && last >= 0) {
        event.preventDefault();
        this.#point(Math.min(Math.max(next, 0), last));
      }
    });
  }

  show(period: Period): void {
    this.#period = period;
    this.#draw();
  }

  /** What people see at one moment, for the test. */
  #nearest(x: number): number | undefined {
    const points = this.#period?.points ?? [];
    let best: number | undefined;
    let closest = Infinity;
    points.forEach((_, index) => {
      const distance = Math.abs((this.#tip?.(index)?.x ?? Infinity) - x);
      if (distance < closest) {
        [best, closest] = [index, distance];
      }
    });
    return best;
  }

  #draw(): void {
    if (!this.#period || this.#width === 0) {
      return;
    }
    this.#index = undefined;
    const svg = document.createElementNS(SVG, "svg");
    this.#tip = this.#paint(svg, this.#period, this.#width);
    this.#figure.querySelector("svg")?.remove();
    this.#figure.querySelector(".tip")?.remove();
    this.#figure.append(svg);
  }

  #point(index: number | undefined): void {
    if (index === this.#index) {
      return;
    }
    this.#index = index;
    const svg = this.#figure.querySelector("svg");
    svg?.querySelector(".cross")?.remove();
    this.#figure.querySelector(".tip")?.remove();
    const found = index === undefined ? undefined : this.#tip?.(index);
    if (!svg || !found) {
      return;
    }
    const { x, rows } = found;
    const height = svg.height.baseVal.value - TIMES;
    draw(svg, "line", { class: "cross", x1: x, x2: x, y1: 0, y2: height });
    const tip = document.createElement("div");
    tip.className = "tip";
    tip.role = "status";
    const when = document.createElement("p");
    when.textContent = new Date(this.#period!.points[index!]!.time * 1000).toLocaleString(
      undefined,
      { weekday: "short", day: "numeric", month: "short", hour: "numeric", minute: "2-digit" },
    );
    const all = document.createElement("dl");
    for (const [name, value] of rows) {
      const row = document.createElement("div");
      const term = document.createElement("dt");
      const what = document.createElement("dd");
      term.textContent = name;
      what.textContent = value;
      row.append(term, what);
      all.append(row);
    }
    tip.append(when, all);
    this.#figure.append(tip);
    const isLeft = x + 16 + tip.offsetWidth < this.#width;
    tip.style.left = `${Math.max(isLeft ? x + 16 : x - 16 - tip.offsetWidth, 0)}px`;
  }
}

/** Writes times below a chart, at most as many as fit. */
function drawTimes(
  svg: SVGElement,
  { from, to }: Period,
  [left, right]: [number, number],
  top: number,
): void {
  const hours = (to - from) / 3600;
  const fits = Math.max(Math.floor((right - left) / 80), 1);
  // Over several days, the time alone doesn't say when that was.
  const steps = [3, 6, 12, 24, 48, 24 * 3, 24 * 7, 24 * 14, 24 * 28].filter((every) => every >= 24 || hours <= 48);
  const every = steps.find((every) => hours / every <= fits)!;
  const start = new Date(from * 1000);
  start.setHours(0, 0, 0, 0);
  // Days can be an hour longer or shorter, so this counts in the person's own time.
  for (let count = 0; ; count += every) {
    const at = new Date(start);
    at.setHours(count);
    const time = at.getTime() / 1000;
    if (time > to) {
      return;
    }
    const x = left + ((time - from) / (to - from)) * (right - left);
    if (x < left + 16 || x > right - 16) {
      continue;
    }
    const text =
      every < 24
        ? at.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" })
        : at.toLocaleDateString(undefined, { day: "numeric", month: "short" });
    draw(svg, "text", { class: "middle", x, y: top + 20 }, text);
  }
}

/** How many desktops were open, and how many people were connected. */
export function paintCount(svg: SVGSVGElement, period: Period, width: number): Tip {
  const [left, right, height] = [36, width - 8, 200];
  svg.setAttribute("height", String(height + TIMES));
  const { from, to, step, points } = period;
  const kinds = ["desktops", "people"] as const;
  const most = roundUp(Math.max(...points.flatMap((point) => kinds.map((kind) => total(point, kind)))));
  const x = (time: number): number => left + ((time - from) / (to - from)) * (right - left);
  const y = (count: number): number => 6 + (height - 6) * (1 - count / most);
  for (const count of [0, most / 2, most]) {
    draw(svg, "line", { class: "grid", x1: left, x2: right, y1: y(count), y2: y(count) });
    draw(svg, "text", { class: "end", x: left - 10, y: y(count) + 5 }, String(count));
  }
  for (const kind of kinds) {
    // Without anything written down there is a gap, not a guess.
    const path = points.map((point, index) => {
      const isNext = index > 0 && point.time - points[index - 1]!.time <= step;
      return `${isNext ? "L" : "M"}${x(point.time)} ${y(total(point, kind))}${isNext ? "" : "h0.1"}`;
    });
    draw(svg, "path", { class: `line ${kind}`, d: path.join("") });
  }
  drawTimes(svg, period, [left, right], height);
  const round = (count: number): string => count.toLocaleString(undefined, { maximumFractionDigits: 1 });
  return (index) => {
    const point = points[index];
    return (
      point && {
        x: x(point.time),
        rows: [
          ["Desktops open", round(total(point, "desktops"))],
          ["People connected", round(total(point, "people"))],
        ],
      }
    );
  };
}

/** The color for a share, between the steps of the page's colors. */
export function shade(share: number): string {
  const place = Math.min(Math.max(share, 0), 1) * 4;
  const step = Math.min(Math.floor(place), 3);
  const more = Math.round((place - step) * 100);
  return `color-mix(in oklab, var(--busy-${step + 1}) ${more}%, var(--busy-${step}))`;
}

/** A line for each server. The darker, the busier. */
export function paintLoad(measure: () => Measure) {
  return (svg: SVGSVGElement, period: Period, width: number): Tip => {
    const { from, to, step, points } = period;
    const what = measure();
    const names = [...new Set(points.flatMap(({ servers }) => Object.keys(servers)))].toSorted(
      (a, b) => a.localeCompare(b, undefined, { numeric: true }),
    );
    const longest = Math.max(...names.map((name) => name.length), 0);
    const isWide = width > 640;
    const left = Math.min(longest * 9 + 16, width / 4);
    const [right, row, top] = [width - (isWide ? 150 : 0), 36, 26];
    const height = top + names.length * row;
    svg.setAttribute("height", String(height + TIMES));
    const x = (time: number): number => left + ((time - from) / (to - from)) * (right - left);
    if (isWide) {
      draw(svg, "text", { class: "end", x: right + 75, y: 14 }, "Average");
      draw(svg, "text", { class: "end", x: width, y: 14 }, "Peak");
    }
    const wide = Math.max((step / (to - from)) * (right - left), 1);
    names.forEach((name, index) => {
      const y = top + index * row;
      const fits = Math.floor((left - 12) / 8);
      const short = name.length > fits ? `${name.slice(0, fits - 1)}\u2026` : name;
      draw(svg, "text", { class: "name", x: 0, y: y + 21 }, short);
      const shares: number[] = [];
      for (const point of points) {
        const share = point.servers[name]?.[what];
        if (share != null) {
          shares.push(share);
          const cell = draw(svg, "rect", {
            x: x(point.time),
            y,
            // A seam between them would look like a pattern.
            width: Math.min(wide + 0.5, Math.max(right - x(point.time), 0)),
            height: row - 4,
          });
          cell.style.fill = shade(share);
        }
      }
      if (shares.length === 0) {
        draw(svg, "text", { x: left, y: y + 21 }, "Nothing measured");
      } else if (isWide) {
        const mean = shares.reduce((sum, share) => sum + share, 0) / shares.length;
        draw(svg, "text", { class: "end", x: right + 75, y: y + 21 }, percent(mean));
        draw(svg, "text", { class: "end", x: width, y: y + 21 }, percent(Math.max(...shares)));
      }
    });
    drawTimes(svg, period, [left, right], height);
    return (index) => {
      const point = points[index];
      return (
        point && {
          x: x(point.time) + wide / 2,
          rows: names.map((name) => [name, percent(point.servers[name]?.[what]) || "No data"]),
        }
      );
    };
  };
}

export function summary({ points }: Period): string {
  const most = (what: "desktops" | "people") =>
    Math.round(Math.max(...points.map((point) => total(point, what)), 0));
  return `Up to ${several(most("desktops"), "desktop")} and ${several(most("people"), "person", "people")}`;
}
