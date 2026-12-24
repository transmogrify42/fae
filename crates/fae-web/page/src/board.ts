// The whiteboard: a white page that everyone shares, over the desktop.

import { BOARD, type Place, type Shown } from "./between.ts";
import { Overlay } from "./overlay.ts";

/** In pixels of the window, around the page, and above it for the tools. */
const EDGE = 24;
const TOP = 60;

/** How many pixels a picture has for one of the page. */
const SHARP = 2;

/** After how long without a line it is news again that someone draws there. */
const QUIET = 60_000;

export class Board {
  #room = document.querySelector<HTMLElement>("#board")!;
  #page = this.#room.querySelector("figure")!;
  readonly overlay = new Overlay(this.#page, true);
  /** Whether this person may use it. */
  isAllowed = false;
  /** When someone else last drew something. None before the first message, which has everything
   * that was there before. */
  #last: number | undefined;

  constructor() {
    document.querySelector("#save")!.addEventListener("click", () => void this.#save());
  }

  allow(isAllowed: boolean): void {
    this.isAllowed = isAllowed;
    this.#last = undefined;
    this.overlay.clear(0n);
  }

  /** Shows what is new, and says whether it is news that someone draws here now. */
  show(shown: Shown): boolean {
    this.overlay.show(shown);
    const now = performance.now();
    if (this.#last === undefined) {
      this.#last = -QUIET;
      return false;
    }
    if (shown.lines.length === 0) {
      return false;
    }
    const isNews = now - this.#last > QUIET && !this.isOpen;
    this.#last = now;
    return isNews;
  }

  get isOpen(): boolean {
    return !this.#room.hidden;
  }

  set isOpen(isOpen: boolean) {
    this.#room.hidden = !isOpen;
    this.place();
  }

  /** The keys go here while it is open. */
  focus(): void {
    this.#room.focus();
  }

  get area(): DOMRect {
    return this.#page.getBoundingClientRect();
  }

  /** As large as the window allows. */
  place(): void {
    const [across, down] = [innerWidth - 2 * EDGE, innerHeight - TOP - EDGE];
    const scale = Math.max(0, Math.min(across / BOARD.width, down / BOARD.height));
    const [width, height] = [BOARD.width * scale, BOARD.height * scale];
    const style = {
      left: `${(innerWidth - width) / 2}px`,
      top: `${TOP + (down - height) / 2}px`,
      width: `${width}px`,
      height: `${height}px`,
    };
    this.overlay.place(style, BOARD);
  }

  has({ x, y }: Place): boolean {
    return x >= 0 && y >= 0 && x < BOARD.width && y < BOARD.height;
  }

  /** Lets this person keep it as a picture. */
  async #save(): Promise<void> {
    const canvas = document.createElement("canvas");
    canvas.width = BOARD.width * SHARP;
    canvas.height = BOARD.height * SHARP;
    const context = canvas.getContext("2d")!;
    context.scale(SHARP, SHARP);
    context.fillStyle = "#fff";
    context.fillRect(0, 0, BOARD.width, BOARD.height);
    this.overlay.paint(context);
    const picture = await new Promise<Blob | null>((done) => canvas.toBlob(done));
    if (picture) {
      const link = document.createElement("a");
      link.href = URL.createObjectURL(picture);
      link.download = "Whiteboard.png";
      link.click();
      setTimeout(() => URL.revokeObjectURL(link.href), 60_000);
    }
  }
}
