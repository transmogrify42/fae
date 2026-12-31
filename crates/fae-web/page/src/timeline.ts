// The time of a recording: which app was in front when, how much people did, where something was
// found, and where the person is.

import type { Busy, Moment, Only, Stretch, Watched } from "./between.ts";

/** How narrow a bar can be, and what an icon needs, in pixels. */
const NARROW = 4;
const ICON = 22;

/** How far apart the points are that show how much people did, and how high the lowest one is. */
const STEP = 3;
const LOWEST = 0.15;

/** Someone who moves the mouse less than this has clicked. */
const STILL = 5;

/** So near to where the recording is, people get hold of that. */
const NEAR = 9;

/** Nobody needs less than this over the whole width, in milliseconds. */
const LEAST = 10_000;

/** How long the mouse has to stay before a small picture is made. */
const PAUSE = 80;

/** How many apps have a color of their own. */
export const COLORS = 8;

type View = { from: number; to: number };

export type Bar = { from: number; to: number; app: string; isMeant: boolean };

/** To see all apps. */
export const ALL: Only = { app: "", kind: "" };

/** What can be seen of the stretches in this part. Very short ones become one with others, and the
 * app that has the most of that time gives it its name. */
export function bars(
  stretches: Stretch[],
  end: number,
  { from, to }: View,
  least: number,
  only = ALL,
): Bar[] {
  const all: (Bar & { most: number })[] = [];
  for (const [index, { at, app, kind }] of stretches.entries()) {
    const isMeant =
      (only.app === "" || only.app === app) && (only.kind === "" || only.kind === kind);
    const until = Math.min(stretches[index + 1]?.at ?? end, to);
    const since = Math.max(at, from);
    const last = all.at(-1);
    if (until <= since) {
      continue;
    }
    if (last && last.app === app && last.isMeant === isMeant && last.to >= since) {
      last.most += until - since;
      last.to = until;
    } else if (last && last.to - last.from < least && last.to >= since) {
      if (until - since > last.most) {
        [last.app, last.isMeant, last.most] = [app, isMeant, until - since];
      }
      last.to = until;
    } else {
      all.push({ from: since, to: until, app, isMeant, most: until - since });
    }
  }
  return all.filter(({ app }) => app !== "").map(({ most, ...bar }) => bar);
}

/** How much people did in each of `count` equal parts, from 0 to 1. */
export function busyness(busy: Busy[], { from, to }: View, count: number): number[] {
  const length = (to - from) / count;
  const all = new Array<number>(count).fill(0);
  for (const { since, until, percent } of busy) {
    const last = Math.min(count - 1, Math.floor((until - from) / length));
    for (let i = Math.max(0, Math.floor((since - from) / length)); i <= last; i++) {
      const start = from + i * length;
      const shared = Math.min(until, start + length) - Math.max(since, start);
      all[i]! += (Math.max(0, shared) / length) * (percent / 100);
    }
  }
  return all;
}

/** The part to see after zooming around a time. More than 1 shows more. */
export function zoom({ from, to }: View, by: number, around: number, whole: View): View {
  const length = Math.min(whole.to - whole.from, Math.max(LEAST, (to - from) * by));
  const share = (around - from) / Math.max(1, to - from);
  return inside({ from: around - share * length, to: around + (1 - share) * length }, whole);
}

/** Moves the part so that it is in the whole. */
function inside({ from, to }: View, whole: View): View {
  const by = Math.max(whole.from - from, Math.min(0, whole.to - to));
  return { from: Math.max(whole.from, from + by), to: Math.min(whole.to, to + by) };
}

export class Timeline {
  #element: HTMLElement;
  #bar: HTMLInputElement;
  #icons: HTMLElement;
  #bars: HTMLElement;
  #busyBars: HTMLElement;
  #found: HTMLElement;
  #period: HTMLElement;
  #card: HTMLElement;
  #there: HTMLElement;
  #picture: HTMLCanvasElement;
  #stretches: Stretch[] = [];
  #busy: Busy[] = [];
  #moments: Moment[] = [];
  /** An address for each picture. */
  #pictures = new Map<string, string>();
  /** Each app keeps its color, whatever else there is. */
  #colors = new Map<string, number>();
  /** What they are for, if they say so. */
  #kinds = new Set<string>();
  #only = ALL;
  #whole: View = { from: 0, to: 1 };
  /** None for all of it. */
  #part: View | undefined;
  #at = 0;
  #drawn = "";
  #chosen: View | undefined;
  #grip: { x: number; at: number; moves: "time" | "period" | undefined } | undefined;
  #hover: number | undefined;
  onSeek = (_: number): void => {};
  onPeek = (_: number): void => {};
  /** Someone wants this part as a video. */
  onExport = (_: View): void => {};
  /** Someone has chosen a period, or none any more. */
  onPeriod = (_: View | undefined): void => {};
  /** How to write a time. */
  time = (_: number): string => "";

  constructor(element: HTMLElement) {
    this.#element = element;
    const find = <Kind extends HTMLElement>(name: string): Kind => element.querySelector<Kind>(name)!;
    this.#bar = find("input");
    this.#icons = find(".icons");
    this.#bars = find(".bars");
    this.#busyBars = find(".busy");
    this.#found = find(".found");
    this.#period = find(".period");
    this.#there = find(".there");
    this.#card = find(".chosen");
    find(".zoom").addEventListener("click", () => {
      this.show(this.#chosen);
      this.choose(undefined);
    });
    find(".export").addEventListener("click", () => this.onExport(this.period));
    this.#picture = find("canvas");
    this.#bar.addEventListener("input", () => this.onSeek(Number(this.#bar.value)));
    element.addEventListener("pointerdown", (event) => this.#press(event));
    element.addEventListener("pointermove", (event) => this.#move(event));
    element.addEventListener("pointerup", (event) => this.#release(event));
    element.addEventListener("pointercancel", () => (this.#grip = undefined));
    element.addEventListener("pointerleave", () => this.#element.classList.remove("shows"));
    element.addEventListener("wheel", (event) => this.#wheel(event), { passive: false });
    new ResizeObserver(() => this.#draw()).observe(element);
  }

  clear(): void {
    this.#pictures.forEach((address) => URL.revokeObjectURL(address));
    this.#pictures.clear();
    this.#colors.clear();
    this.#kinds.clear();
    [this.#stretches, this.#busy, this.#moments] = [[], [], []];
    this.#only = ALL;
    this.#part = this.#grip = undefined;
    this.choose(undefined);
    this.#draw();
  }

  follow({ start, at, end, isPlaying }: Watched): void {
    this.#whole = { from: start, to: Math.max(end, start + 1) };
    this.#at = at;
    if (this.#part) {
      const length = this.#part.to - this.#part.from;
      const isGone = at > this.#part.to || at < this.#part.from;
      // The part goes along like a page that turns.
      const part = isGone && isPlaying ? { from: at, to: at + length } : this.#part;
      this.#part = inside(part, this.#whole);
    }
    this.#draw();
  }

  setApps(
    stretches: Stretch[],
    icons: { app: string; picture: Uint8Array }[],
    busy: Busy[],
  ): void {
    [this.#stretches, this.#busy] = [stretches, busy];
    for (const { app, kind } of stretches) {
      kind !== "" && this.#kinds.add(kind);
      if (app !== "" && !this.#colors.has(app)) {
        this.#colors.set(app, this.#colors.size + 1);
      }
    }
    for (const { app, picture } of icons) {
      if (!this.#pictures.has(app)) {
        const file = new Blob([picture as Uint8Array<ArrayBuffer>], { type: "image/png" });
        this.#pictures.set(app, URL.createObjectURL(file));
      }
    }
    this.#draw();
  }

  /** Those that were in front, in the order of their colors. */
  get apps(): string[] {
    return [...this.#colors.keys()];
  }

  /** What these are for. */
  get kinds(): string[] {
    return [...this.#kinds].sort();
  }

  /** Shows only these in color. */
  set only(only: Only) {
    this.#only = only;
    this.#draw();
  }

  set moments(moments: Moment[]) {
    this.#moments = moments;
    this.#drawFound();
  }

  /** The app's picture, or the first letter of its name. */
  badge(app: string): HTMLElement {
    const badge = document.createElement("span");
    badge.className = "badge";
    this.#paint(badge, app);
    const address = this.#pictures.get(app);
    if (address) {
      const image = document.createElement("img");
      image.src = address;
      image.alt = "";
      badge.append(image);
    } else {
      badge.classList.add("letter");
      badge.textContent = app.slice(0, 1).toUpperCase();
    }
    return badge;
  }

  choose(period: View | undefined): void {
    this.#chosen = period;
    this.#draw();
    this.onPeriod(period);
  }

  /** Shows this part over the whole width. */
  show(part: View | undefined): void {
    this.#part = part && zoom(part, 1.1, (part.from + part.to) / 2, this.#whole);
    this.#draw();
  }

  /** What someone has chosen, or all of it. */
  get period(): View {
    return this.#chosen ?? this.#whole;
  }

  zoom(by: number, around = this.#at): void {
    const part = zoom(this.#view, by, around, this.#whole);
    const isAll = part.from <= this.#whole.from && part.to >= this.#whole.to;
    this.#part = isAll ? undefined : part;
    this.#draw();
  }

  /** What is at the time under the mouse. */
  showPicture(at: number, picture: ImageBitmap): void {
    if (at === this.#hover) {
      this.#picture.width = picture.width;
      this.#picture.height = picture.height;
      this.#picture.getContext("2d")!.drawImage(picture, 0, 0);
      this.#there.classList.add("has-picture");
    }
    picture.close();
  }

  get #view(): View {
    return this.#part ?? this.#whole;
  }

  #share(at: number): number {
    const { from, to } = this.#view;
    return ((at - from) / (to - from)) * 100;
  }

  #timeAt(x: number): number {
    const { left, width } = this.#element.getBoundingClientRect();
    const { from, to } = this.#view;
    return Math.round(from + Math.min(1, Math.max(0, (x - left) / width)) * (to - from));
  }

  #paint(element: HTMLElement, app: string): void {
    const color = this.#colors.get(app) ?? 0;
    element.dataset.color = String(color > COLORS ? 0 : color);
  }

  #draw(): void {
    const { from, to } = this.#view;
    this.#bar.min = String(Math.round(from));
    this.#bar.max = String(Math.round(to));
    this.#bar.value = String(this.#at);
    this.#bar.ariaValueText = this.time(this.#at);
    this.#element.style.setProperty("--at", `${this.#share(this.#at)}%`);
    this.#element.classList.toggle("away", this.#at < from || this.#at > to);
    this.#period.hidden = this.#chosen === undefined;
    if (this.#chosen) {
      const [left, right] = [this.#chosen.from, this.#chosen.to].map((at) =>
        Math.min(100, Math.max(0, this.#share(at))),
      ) as [number, number];
      Object.assign(this.#period.style, { left: `${left}%`, width: `${right - left}%` });
      this.#card.style.left = `${(left + right) / 2}%`;
      const { from, to } = this.#chosen;
      this.#card.querySelector("output")!.textContent = `${this.time(from)} to ${this.time(to)}`;
    }
    this.#card.hidden = this.#chosen === undefined || this.#grip !== undefined;
    // The rest hardly ever changes.
    const width = this.#element.clientWidth;
    const now = [
      ...[from, to, width, this.#stretches.length, this.#busy.length, this.#pictures.size],
      ...[this.#only.app, this.#only.kind],
    ].join();
    if (now === this.#drawn || width === 0) {
      return;
    }
    this.#drawn = now;
    this.#drawBars(width);
    this.#drawFound();
  }

  #drawBars(width: number): void {
    const perPixel = (this.#view.to - this.#view.from) / width;
    const all = bars(this.#stretches, this.#whole.to, this.#view, NARROW * perPixel, this.#only);
    const icons: HTMLElement[] = [];
    let free = 0;
    const drawn = all.map(({ from, to, app, isMeant }) => {
      const bar = document.createElement("i");
      const [left, right] = [this.#share(from), this.#share(to)];
      Object.assign(bar.style, { left: `${left}%`, width: `calc(${right - left}% - 2px)` });
      this.#paint(bar, app);
      bar.classList.toggle("other", !isMeant);
      const start = (left / 100) * width;
      if (isMeant && start >= free && (right / 100) * width - start >= ICON * 0.75) {
        const icon = this.badge(app);
        icon.style.left = `min(${left}%, calc(100% - ${ICON}px))`;
        icons.push(icon);
        free = start + ICON;
      }
      return bar;
    });
    this.#busyBars.replaceChildren(...drawn.map((bar) => bar.cloneNode()));
    this.#bars.replaceChildren(...drawn);
    const count = Math.ceil(width / STEP);
    const points = busyness(this.#busy, this.#view, count).map((share, i) => {
      const height = share && LOWEST + (1 - LOWEST) * share;
      return `${(((i + 0.5) / count) * 100).toFixed(2)}% ${((1 - height) * 100).toFixed(1)}%`;
    });
    this.#busyBars.style.clipPath = `polygon(0 100%, ${points.join()}, 100% 100%)`;
    this.#icons.replaceChildren(...icons);
  }

  #drawFound(): void {
    const marks = this.#moments.map(({ at }) => {
      const mark = document.createElement("i");
      const share = this.#share(at);
      mark.style.left = `${share}%`;
      mark.hidden = share < 0 || share > 100;
      return mark;
    });
    this.#found.replaceChildren(...marks);
  }

  #press(event: PointerEvent): void {
    if (event.button !== 0 || (event.target as HTMLElement).closest(".chosen")) {
      return;
    }
    event.preventDefault();
    this.#bar.focus({ focusVisible: false } as FocusOptions);
    this.#element.setPointerCapture(event.pointerId);
    const { left, width } = this.#element.getBoundingClientRect();
    const head = left + (this.#share(this.#at) / 100) * width;
    // Fingers can't move over it without touching, so they always look around.
    const isHead = event.pointerType === "touch" || Math.abs(event.clientX - head) <= NEAR;
    this.#grip = { x: event.clientX, at: this.#timeAt(event.clientX), moves: isHead ? "time" : undefined };
    if (event.pointerType === "touch") {
      this.onSeek(this.#grip.at);
    }
  }

  #move(event: PointerEvent): void {
    const at = this.#timeAt(event.clientX);
    this.#showThere(event, at);
    if (!this.#grip) {
      return;
    }
    if (!this.#grip.moves && Math.abs(event.clientX - this.#grip.x) > STILL) {
      this.#grip.moves = "period";
    }
    if (this.#grip.moves === "time") {
      this.onSeek(at);
    } else if (this.#grip.moves === "period") {
      this.#chosen = { from: Math.min(at, this.#grip.at), to: Math.max(at, this.#grip.at) };
      this.#draw();
    }
  }

  #release(event: PointerEvent): void {
    const grip = this.#grip;
    this.#grip = undefined;
    if (grip && !grip.moves) {
      this.onSeek(this.#timeAt(event.clientX));
      this.choose(undefined);
    } else if (grip?.moves === "period") {
      this.choose(this.#chosen);
      this.#element.classList.remove("shows");
    }
  }

  #wheel(event: WheelEvent): void {
    event.preventDefault();
    if (Math.abs(event.deltaX) > Math.abs(event.deltaY)) {
      const { from, to } = this.#view;
      const by = (event.deltaX / this.#element.clientWidth) * (to - from);
      this.#part &&= inside({ from: from + by, to: to + by }, this.#whole);
      this.#draw();
    } else {
      this.zoom(Math.exp(event.deltaY / 300), this.#timeAt(event.clientX));
    }
  }

  /** What was where the mouse is. */
  #showThere({ clientX, pointerType }: PointerEvent, at: number): void {
    // The buttons for the chosen period are where this would be.
    const isChosen = this.#chosen && !this.#grip && at >= this.#chosen.from && at <= this.#chosen.to;
    if (pointerType === "touch" || isChosen) {
      this.#element.classList.remove("shows");
      return;
    }
    const { left, width } = this.#element.getBoundingClientRect();
    const stretch = this.#stretches.findLast((stretch) => stretch.at <= at);
    const [name, title, time] = ["strong", ":scope > span", "time"].map(
      (part) => this.#there.querySelector<HTMLElement>(part)!,
    ) as [HTMLElement, HTMLElement, HTMLElement];
    name.replaceChildren(...(stretch?.app ? [this.badge(stretch.app), stretch.app] : []));
    if (stretch?.kind) {
      const kind = document.createElement("small");
      kind.textContent = stretch.kind;
      name.append(kind);
    }
    title.textContent = stretch?.title === stretch?.app ? "" : (stretch?.title ?? "");
    time.textContent = this.time(at);
    this.#element.classList.add("shows");
    // It stays in the window.
    const half = this.#there.offsetWidth / 2 + 8;
    const x = Math.min(innerWidth - half, Math.max(half, clientX)) - left;
    this.#there.style.left = `${Math.min(width + half, x)}px`;
    this.#hover = at;
    setTimeout(() => this.#hover === at && this.#element.classList.contains("shows") && this.onPeek(at), PAUSE);
  }
}
