// Lets two fingers zoom and move the picture of a desktop that is too large for the screen.

import type { Place } from "./between.ts";

type Box = { left: number; top: number; width: number; height: number };

/** How large a pixel of the desktop can get, in pixels of the page. */
const LARGEST = 2;

/** How long a finger waits for a second one, and how far it may slip meanwhile. */
const WAIT = 70;
const SLIP = 8;

/** How much shows below the place where someone writes, in pixels of the page. */
const LINE_OF_TEXT = 48;

/** Which part of a picture shows. */
export class View {
  /** One is where all of it fits. */
  #zoom = 1;
  #left = 0;
  #top = 0;
  #fitting = 1;
  #canZoom = false;

  /** Whether there is more to see than what fits. */
  get canZoom(): boolean {
    return this.#canZoom;
  }

  /** Where the picture goes, if this is its scale without zooming. It never leaves a gap that it
   * could fill. */
  place(size: { width: number; height: number }, fitting: number, room: Box): Box {
    this.#fitting = fitting;
    // A keyboard can cover some of what would fit.
    this.#canZoom = fitting < 1 || size.height * fitting > room.height;
    if (!this.#canZoom) {
      this.#zoom = 1;
    }
    const scale = fitting * this.#zoom;
    const [width, height] = [size.width * scale, size.height * scale];
    this.#left = inside(this.#left, width, room.left, room.width);
    this.#top = inside(this.#top, height, room.top, room.height);
    return { left: this.#left, top: this.#top, width, height };
  }

  /** Moves this height of the page above what covers the page from the edge on. Returns how far. */
  reveal(y: number, edge: number): number {
    const up = Math.max(0, y + LINE_OF_TEXT - edge);
    this.#top -= up;
    return up;
  }

  /** What was between two fingers stays there. */
  follow([a, b]: [Place, Place], [c, d]: [Place, Place]): void {
    const apart = (one: Place, other: Place): number => Math.hypot(one.x - other.x, one.y - other.y);
    const wanted = (this.#zoom * apart(c, d)) / Math.max(1, apart(a, b));
    const zoom = Math.min(Math.max(1, LARGEST / this.#fitting), Math.max(1, wanted));
    const grows = zoom / this.#zoom;
    this.#left = (c.x + d.x) / 2 - ((a.x + b.x) / 2 - this.#left) * grows;
    this.#top = (c.y + d.y) / 2 - ((a.y + b.y) / 2 - this.#top) * grows;
    this.#zoom = zoom;
  }
}

function inside(at: number, length: number, start: number, room: number): number {
  return length <= room
    ? start + Math.floor((room - length) / 2)
    : Math.min(start, Math.max(start + room - length, at));
}

/** Tells the fingers that zoom from those that are for the desktop. */
export class Pinch {
  #at = new Map<number, Place>();
  /** The first finger, until it is clear what it does. */
  #waiting: { event: PointerEvent; timer: number } | undefined;
  #isZooming = false;
  /** This finger is for the desktop. */
  #start: (event: PointerEvent) => void;
  /** It was, but another one has joined it. */
  #stop: (event: PointerEvent) => void;
  #follow: View["follow"];

  constructor(
    start: (event: PointerEvent) => void,
    stop: (event: PointerEvent) => void,
    follow: View["follow"],
  ) {
    this.#start = start;
    this.#stop = stop;
    this.#follow = follow;
  }

  down(event: PointerEvent): void {
    this.#at.set(event.pointerId, { x: event.clientX, y: event.clientY });
    if (this.#at.size === 1) {
      this.#waiting = { event, timer: setTimeout(() => this.#decide(), WAIT) };
    } else if (!this.#isZooming) {
      this.#isZooming = true;
      if (!this.#waiting) {
        this.#stop(event);
      }
      this.#forget();
    }
  }

  /** Returns whether it is for the desktop. */
  move({ pointerId, clientX: x, clientY: y }: PointerEvent): boolean {
    const old = this.#at.get(pointerId);
    if (!old) {
      return !this.#isZooming;
    }
    if (this.#isZooming) {
      const other = [...this.#at].find(([id]) => id !== pointerId)?.[1];
      this.#at.set(pointerId, { x, y });
      if (other) {
        this.#follow([old, other], [{ x, y }, other]);
      }
      return false;
    }
    if (this.#waiting && Math.hypot(x - old.x, y - old.y) > SLIP) {
      this.#decide();
    }
    return !this.#waiting;
  }

  /** Returns whether it was for the desktop. */
  up({ pointerId }: PointerEvent): boolean {
    const wasZooming = this.#isZooming;
    if (this.#at.delete(pointerId)) {
      this.#decide();
      this.#isZooming &&= this.#at.size > 0;
    }
    return !wasZooming;
  }

  #decide(): void {
    const { event } = this.#waiting ?? {};
    this.#forget();
    if (event) {
      this.#start(event);
    }
  }

  #forget(): void {
    clearTimeout(this.#waiting?.timer);
    this.#waiting = undefined;
  }
}
