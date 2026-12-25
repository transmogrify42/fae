// The one thing that floats over a desktop. It takes the shape of what there is to do: the faces
// of who is there, an answer to someone, the list of people, or a pen.

import type { Kind } from "./device.ts";

const CALM = matchMedia("(prefers-reduced-motion: reduce)");

const over = document.querySelector<HTMLElement>("#over")!;
/** The panel, and what can be next to it. */
const row = document.querySelector<HTMLElement>("#row")!;
const island = document.querySelector<HTMLElement>("#island")!;
const faces = find("#faces");

/** The line is what is left of it when someone hides it. Nobody is watched without a sign. */
export type Shape = "faces" | "question" | "list" | "pen" | "line" | "alone" | "said" | "chat" | "call" | Kind;

/** Where the browser keeps what this person has chosen. */
const PLACE = "people";
const SIDE = "people-side";

/** How far a finger or the mouse can slip in a click. */
const SLIP = 4;

/** How far an arrow key moves it, as a share of the way. */
const STEP = 0.05;

/** How long it shows itself when someone joins. */
const NEWS = 4000;

/** How long the mouse has to rest at the top edge before a hidden panel comes out, so that it
 * isn't in the way of someone who only passes. */
const REST = 400;

/** How far that can be from the panel, in pixels, and how far away the mouse is gone again. */
const REACH = 100;
const GONE = 90;

/** A finger can't rest there without touching something. It pulls the panel out of the top edge:
 * from at most this far below it, to at least that far. */
const PULL = { from: 16, to: 40 };

let isNear = false;
let resting: number | undefined;
let news: number | undefined;

/** Lets people choose where it is, and tells when it may need another shape. */
export function setUp(onChange: (hasChosen: boolean) => void): void {
  const places = [...island.querySelectorAll<HTMLInputElement>("[name=place]")];
  const kept = places.find(({ value }) => value === localStorage.getItem(PLACE)) ?? places[0]!;
  kept.checked = true;
  over.dataset.place = kept.value;
  for (const place of places) {
    place.addEventListener("change", () => {
      localStorage.setItem(PLACE, place.value);
      over.dataset.place = place.value;
      onChange(true);
    });
  }
  for (const [name, near] of [["pointerenter", true], ["pointerleave", false]] as const) {
    island.addEventListener(name, ({ pointerType }) => {
      // A finger also leaves when it is lifted.
      if (pointerType !== "touch") {
        isNear = near;
        onChange(false);
      }
    });
  }
  // Someone who has called it up with a key goes back to the desktop.
  island.addEventListener("focusout", ({ relatedTarget }) => {
    if (isNear && !has(relatedTarget)) {
      isNear = island.matches(":hover");
      onChange(false);
    }
  });
  followPulls(onChange);
  addEventListener("pointermove", ({ clientX, clientY, pointerType }) => {
    if (pointerType === "touch") {
      return;
    }
    const isThere = isBeside(clientX);
    if (clientY > 1 || !isThere) {
      clearTimeout(resting);
      resting = undefined;
    } else if (!isNear) {
      resting ??= setTimeout(() => {
        isNear = true;
        onChange(false);
      }, REST);
    }
    if (isNear && (clientY > GONE || !isThere)) {
      isNear = false;
      onChange(false);
    }
  });
  faces.addEventListener("focus", () => onChange(false));
  faces.addEventListener("blur", () => onChange(false));
  move(Number(localStorage.getItem(SIDE) ?? 0.5));
  // On a phone, the button for the keyboard is often there alone.
  [faces, row.querySelector<HTMLElement>("button.keyboard")!].forEach(followDrags);
}

/** Whether someone there means the panel. */
function isBeside(x: number): boolean {
  // While it is hidden, it has no width and no place of its own.
  const half = row.offsetWidth / 2;
  const middle = half + side() * (over.clientWidth - 2 * half);
  return Math.abs(x - middle) < half + REACH;
}

function followPulls(onChange: (hasChosen: boolean) => void): void {
  let puller: number | undefined;
  const set = (near: boolean): void => {
    if (isNear !== near) {
      isNear = near;
      onChange(false);
    }
  };
  addEventListener("pointerdown", ({ pointerType, pointerId, clientX, clientY, target }) => {
    // The button for the keyboard is where most people pull.
    if (pointerType === "touch" && !island.contains(target as Node)) {
      puller = clientY <= PULL.from && isBeside(clientX) ? pointerId : undefined;
      set(false);
    }
  });
  addEventListener("pointermove", ({ pointerId, clientY }) => {
    if (pointerId === puller && clientY >= PULL.to) {
      puller = undefined;
      set(true);
    }
  });
}

/** From zero at the left to one at the right. */
function move(side: number): void {
  const inside = Math.min(1, Math.max(0, side || 0));
  row.style.setProperty("--side", String(inside));
  localStorage.setItem(SIDE, String(inside));
}

function side(): number {
  return Number(row.style.getPropertyValue("--side"));
}

function followDrags(handle: HTMLElement): void {
  let from: { x: number; side: number } | undefined;
  let hasMoved = false;
  handle.addEventListener("pointerdown", (event) => {
    hasMoved = false;
    from = event.button === 0 ? { x: event.clientX, side: side() } : undefined;
    // A fast mouse is somewhere else before the first move.
    handle.setPointerCapture(event.pointerId);
  });
  handle.addEventListener("pointermove", ({ clientX }) => {
    if (from && (hasMoved || Math.abs(clientX - from.x) > SLIP)) {
      hasMoved = true;
      move(from.side + (clientX - from.x) / (over.clientWidth - row.offsetWidth));
    }
  });
  for (const name of ["pointerup", "pointercancel"]) {
    handle.addEventListener(name, () => (from = undefined));
  }
  // The end of a drag is no click.
  handle.addEventListener("click", (event) => hasMoved && event.stopImmediatePropagation());
  handle.addEventListener("keydown", ({ key }) => {
    hasMoved = false;
    if (key === "ArrowLeft" || key === "ArrowRight") {
      move(side() + (key === "ArrowLeft" ? -STEP : STEP));
    }
  });
}

export function isHidden(): boolean {
  return over.dataset.place === "hide";
}

/** Whether someone has looked for it, or it has something new. */
export function isWanted(): boolean {
  return isNear || news !== undefined || island.querySelector(":focus-visible") !== null;
}

/** Whether only the line should show. */
export function isAway(): boolean {
  return isHidden() && !isWanted();
}

/** Brings it out for someone who uses the keyboard. */
export function callUp(): void {
  isNear = true;
}

/** Gives the keyboard to the first thing in it. */
export function takeKeyboard(): void {
  const buttons = [...island.querySelectorAll("button")];
  buttons.find((button) => button.checkVisibility({ visibilityProperty: true }))?.focus();
}

/** Shows it for a moment even if it is hidden. */
export function showNews(onChange: () => void): void {
  clearTimeout(news);
  news = setTimeout(() => {
    news = undefined;
    onChange();
  }, NEWS);
}

/** How much of the window it takes away from the desktop. */
export function strip(): number {
  // For someone alone it comes and goes, and the desktop shouldn't change its size with that.
  const isAlone = island.hidden || island.dataset.shape === "alone";
  const isDocked = over.dataset.place === "dock" && !isAlone;
  return isDocked ? 3 * parseFloat(getComputedStyle(document.documentElement).fontSize) : 0;
}

/** Changes what is in it, and lets it grow or shrink into that. */
export function reshape(change: () => void): void {
  const before = island.getBoundingClientRect();
  change();
  const after = island.getBoundingClientRect();
  const isSame = before.width === after.width && before.height === after.height;
  if (isSame || before.width === 0 || after.width === 0 || CALM.matches) {
    return;
  }
  const size = ({ width, height }: DOMRect): Keyframe => ({
    width: `${width}px`,
    height: `${height}px`,
  });
  // Fast at first and slow at the end, like something that has weight.
  island.animate([size(before), size(after)], {
    duration: 420,
    easing: "cubic-bezier(0.22, 1, 0.3, 1)",
  });
}

export function setShape(shape: Shape): void {
  island.dataset.shape = shape;
}

/** Whether something is a part of it, or of the strip that it is in. */
export function has(target: EventTarget | null): boolean {
  return target instanceof Node && over.contains(target);
}

export function find<Kind extends HTMLElement>(what: string): Kind {
  return island.querySelector<Kind>(what)!;
}
