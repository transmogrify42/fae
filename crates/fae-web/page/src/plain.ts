// Draws without a GPU. That takes a while, so it only touches what looks different from before.

import { SIDE, runs } from "./blocks.ts";
import type { Painter } from "./painter.ts";
import type { Exports } from "./strips.ts";
import type { Planes } from "./video.ts";

/** Returns where to draw chosen blocks: left, top, right and bottom. Those below each other that are
 * equally wide become one area. */
export function areas(chosen: Uint8Array, across: number): [number, number, number, number][] {
  const result: [number, number, number, number][] = [];
  let above: [number, number, number, number][] = [];
  for (let first = 0, row = 0; first < chosen.length; first += across, row++) {
    above = runs(chosen.subarray(first, first + across)).map(([left, right]) => {
      const same = above.find((area) => area[0] === left && area[2] === right);
      if (same) {
        same[3]++;
        return same;
      }
      const area: [number, number, number, number] = [left, row, right, row + 1];
      result.push(area);
      return area;
    });
  }
  return result;
}

/** So many rows of blocks are drawn at a time. More don't fit into the CPU's cache. */
const ROWS = 4;

/** Gives memory back once nothing draws with it any more. */
const UNUSED = new FinalizationRegistry<{ exports: Exports; colors: number }>(({ exports, colors }) =>
  exports.end(colors),
);

export class PlainPainter implements Painter {
  #canvas: OffscreenCanvas;
  #context: OffscreenCanvasRenderingContext2D;
  #exports: Exports;
  /** What works out the colors. */
  #colors: number;
  #hasDetails = false;
  #isFull = false;

  constructor(canvas: OffscreenCanvas, exports: Exports) {
    // Its pictures needn't wait for the rest of the page.
    const context = canvas.getContext("2d", { alpha: false, desynchronized: true });
    if (!context) {
      throw new Error("This browser can't draw");
    }
    this.#canvas = canvas;
    this.#context = context;
    this.#exports = exports;
    this.#colors = exports.begin();
    UNUSED.register(this, { exports, colors: this.#colors });
  }

  get hasDetails(): boolean {
    return this.#hasDetails || this.#isFull;
  }

  room(isDetails: boolean, bytes: number): Uint8Array {
    return this.#bytes(this.#exports.room_for(this.#colors, isDetails, bytes), bytes);
  }

  setVideo(planes: Planes): void {
    this.#isFull = planes.isFull;
    this.#set(planes, false);
  }

  setDetails(planes: Planes | undefined): void {
    this.#hasDetails = planes !== undefined;
    if (planes) {
      this.#set(planes, true);
    } else {
      this.#exports.forget_details(this.#colors);
    }
  }

  setBlocks(state: Uint8Array): void {
    const to = this.#exports.room(state.length);
    this.#bytes(to, state.length).set(state);
    this.#exports.set_blocks(this.#colors, state.length);
  }

  setOriginal(
    strip: ImageData,
    row: number,
    places: (readonly [number, number])[],
    [width, height]: [number, number],
  ): void {
    this.#resize(width, height);
    let skipped = 0;
    for (const [left, right] of places) {
      const wide = right - left;
      this.#context.putImageData(strip, left - skipped, row * SIDE, skipped, 0, wide, strip.height);
      skipped += wide;
    }
  }

  draw(width: number, height: number): void {
    this.#resize(width, height);
    const across = Math.ceil(width / SIDE);
    for (let first = 0; first * SIDE < height; first += ROWS) {
      const rows = Math.min(ROWS, Math.ceil(height / SIDE) - first);
      const isNew = this.#exports.draw(this.#colors, first, rows);
      const wanted = areas(this.#bytes(isNew, across * rows), across);
      if (wanted.length === 0) {
        continue;
      }
      const all = this.#bytes(this.#exports.pixels(this.#colors), width * rows * SIDE * 4);
      const pixels = new ImageData(new Uint8ClampedArray(all.buffer, all.byteOffset, all.length), width);
      for (const [left, top, right, bottom] of wanted) {
        const [x, y] = [left * SIDE, top * SIDE];
        const size = [right * SIDE - x, bottom * SIDE - y] as const;
        this.#context.putImageData(pixels, 0, first * SIDE, x, y, ...size);
      }
    }
  }

  #set({ width, height, isFull, layout }: Planes, isDetails: boolean): void {
    const [first, second, third] = layout as [PlaneLayout, PlaneLayout, PlaneLayout | undefined];
    const planes = [first, second, third ?? { ...second, offset: second.offset + 1 }];
    const places = planes.flatMap(({ offset, stride }) => [offset, stride]);
    const step = third ? 1 : 2;
    if (!this.#exports.set(this.#colors, isDetails, width, height, isFull, step, ...places)) {
      throw new Error("The video has an impossible size");
    }
  }

  /** Until something needs more memory. */
  #bytes(from: number, count: number): Uint8Array<ArrayBuffer> {
    return new Uint8Array(this.#exports.memory.buffer as ArrayBuffer, from, count);
  }

  #resize(width: number, height: number): void {
    if (this.#canvas.width !== width || this.#canvas.height !== height) {
      this.#canvas.width = width;
      this.#canvas.height = height;
    }
  }
}
