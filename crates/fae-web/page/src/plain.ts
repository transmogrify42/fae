// Draws without a GPU. That takes a while, so it only touches what is out of date.

import { SIDE, runs } from "./blocks.ts";
import type { Painter } from "./painter.ts";
import type { Decoded, Planes } from "./video.ts";

/** Colors can come out this far below 0, and above 255. */
const BEYOND = 512;

/** Numbers in fixed point have this many bits after the point. */
const BITS = 14;

/** Everything from -BEYOND on, as it can be shown. */
const LIMITED = new Uint8Array(256 + 2 * BEYOND).map((_, i) =>
  Math.min(Math.max(i - BEYOND, 0), 255),
);

/** What each value adds, from BT.709 with limited range. */
function table(middle: number, factor: number): Int32Array {
  return Int32Array.from({ length: 256 }, (_, i) =>
    Math.round((i - middle) * factor * 255 * (1 << BITS)),
  );
}

// Moved up so that all sums are above 0, and by a half so that cutting off the end rounds.
const LUMA = table(16, 1 / 219).map((value) => value + ((BEYOND * 2 + 1) << (BITS - 1)));
const RED_FROM_V = table(128, 1.5748 / 224);
const GREEN_FROM_U = table(128, -0.1873 / 224);
const GREEN_FROM_V = table(128, -0.4681 / 224);
const BLUE_FROM_U = table(128, 1.8556 / 224);

/** Where a plane is, and how far apart its values are. */
type Plane = PlaneLayout & { step: number };

function three({ layout }: Planes): [Plane, Plane, Plane] {
  const [first, second, third] = layout as [PlaneLayout, PlaneLayout, PlaneLayout | undefined];
  const luma = { ...first, step: 1 };
  return third
    ? [luma, { ...second, step: 1 }, { ...third, step: 1 }]
    : [luma, { ...second, step: 2 }, { ...second, offset: second.offset + 1, step: 2 }];
}

/** Returns a pixel as it is in memory: red, green, blue and 255. */
function pixel(light: number, red: number, green: number, blue: number): number {
  return (
    LIMITED[(light + red) >> BITS]! |
    (LIMITED[(light + green) >> BITS]! << 8) |
    (LIMITED[(light + blue) >> BITS]! << 16) |
    (255 << 24)
  );
}

/** The same for a pixel with a color of its own, which can be beyond what a byte has. */
function sharp(y: number, u: number, v: number): number {
  const blue = LIMITED[BEYOND + u]!;
  const red = LIMITED[BEYOND + v]!;
  return pixel(
    LUMA[y]!,
    RED_FROM_V[red]!,
    GREEN_FROM_U[blue]! + GREEN_FROM_V[red]!,
    BLUE_FROM_U[blue]!,
  );
}

/** Works out these pixels of a row of blocks. `state` is that of the whole row of blocks, and
 * `pixels` begins with it. */
export function convert(
  pixels: Uint32Array,
  video: Planes,
  details: Planes | undefined,
  state: Uint8Array,
  [top, bottom]: [number, number],
  [left, right]: [number, number],
): void {
  const { width, height, data } = video;
  const [luma, blue, red] = three(video);
  const [places, blueDiagonal, redDiagonal] = three(details ?? video);
  const more = (details ?? video).data;
  if (video.isFull) {
    for (let y = top; y < bottom; y++) {
      const [lumaRow, blueRow, redRow] = [luma, blue, red].map((it) => it.offset + y * it.stride) as [
        number,
        number,
        number,
      ];
      const to = (y - top) * width;
      for (let x = left; x < right; x++) {
        pixels[to + x] = sharp(data[lumaRow + x]!, data[blueRow + x]!, data[redRow + x]!);
      }
    }
    return;
  }
  const middle = width / 2;
  for (let y = top; y < bottom; y += 2) {
    const pair = y / 2;
    const above = luma.offset + y * luma.stride;
    const below = above + luma.stride;
    const blueRow = blue.offset + pair * blue.stride;
    const redRow = red.offset + pair * red.stride;
    const acrossRow = places.offset + pair * places.stride;
    const downRow = acrossRow + (height / 2) * places.stride;
    const blueDiagonalRow = blueDiagonal.offset + pair * blueDiagonal.stride;
    const redDiagonalRow = redDiagonal.offset + pair * redDiagonal.stride;
    const to = (y - top) * width;
    const toBelow = to + width;
    for (let x = left; x < right; x += 2) {
      const at = x >> 1;
      const u = data[blueRow + at * blue.step]!;
      const v = data[redRow + at * red.step]!;
      if (details === undefined || (state[x >> 4]! & 1) !== 0) {
        const r = RED_FROM_V[v]!;
        const g = GREEN_FROM_U[u]! + GREEN_FROM_V[v]!;
        const b = BLUE_FROM_U[u]!;
        pixels[to + x] = pixel(LUMA[data[above + x]!]!, r, g, b);
        pixels[to + x + 1] = pixel(LUMA[data[above + x + 1]!]!, r, g, b);
        pixels[toBelow + x] = pixel(LUMA[data[below + x]!]!, r, g, b);
        pixels[toBelow + x + 1] = pixel(LUMA[data[below + x + 1]!]!, r, g, b);
        continue;
      }
      const uAcross = more[acrossRow + at]! - 128;
      const vAcross = more[acrossRow + middle + at]! - 128;
      const uDown = more[downRow + at]! - 128;
      const vDown = more[downRow + middle + at]! - 128;
      const uDiagonal = more[blueDiagonalRow + at * blueDiagonal.step]! - 128;
      const vDiagonal = more[redDiagonalRow + at * redDiagonal.step]! - 128;
      pixels[to + x] = sharp(
        data[above + x]!, u + uAcross + uDown + uDiagonal, v + vAcross + vDown + vDiagonal,
      );
      pixels[to + x + 1] = sharp(
        data[above + x + 1]!, u - uAcross + uDown - uDiagonal, v - vAcross + vDown - vDiagonal,
      );
      pixels[toBelow + x] = sharp(
        data[below + x]!, u + uAcross - uDown - uDiagonal, v + vAcross - vDown - vDiagonal,
      );
      pixels[toBelow + x + 1] = sharp(
        data[below + x + 1]!, u - uAcross - uDown + uDiagonal, v - vAcross - vDown + vDiagonal,
      );
    }
  }
}

/** Marks the blocks where two pictures of a video differ. Returns false if they can't be compared. */
export function compare(now: Planes, before: Planes, changed: Uint8Array): boolean {
  const { width, height, isFull, layout } = now;
  // Four values at a time are much faster than one.
  const isAligned = layout.every(({ offset, stride }, i) => {
    const old = before.layout[i];
    return offset % 4 === 0 && stride % 4 === 0 && old?.offset === offset && old.stride === stride;
  });
  // After a damaged picture, both can be in the same place.
  if (now.data === before.data || !isAligned) {
    return false;
  }
  if (before.width !== width || before.height !== height || before.isFull !== isFull) {
    return false;
  }
  const [all, old] = [now, before].map(
    ({ data }) => new Uint32Array(data.buffer, data.byteOffset, data.length >> 2),
  ) as [Uint32Array, Uint32Array];
  const across = Math.ceil(width / SIDE);
  layout.forEach(({ offset, stride }, plane) => {
    const isHalf = plane > 0 && !isFull;
    const side = isHalf ? SIDE / 2 : SIDE;
    const words = (isHalf && layout.length === 3 ? side : SIDE) / 4;
    const rows = isHalf ? Math.ceil(height / 2) : height;
    for (let y = 0; y < rows; y++) {
      const from = (offset + y * stride) / 4;
      const end = from + stride / 4;
      const first = Math.floor(y / side) * across;
      for (let block = 0, at = from; block < across; block++, at += words) {
        if (changed[first + block] === 0) {
          for (let i = at; i < at + words && i < end; i++) {
            if (all[i] !== old[i]) {
              changed[first + block] = 1;
              break;
            }
          }
        }
      }
    }
  });
  return true;
}

export class PlainPainter implements Painter {
  #canvas: OffscreenCanvas;
  #context: OffscreenCanvasRenderingContext2D;
  #frame: VideoFrame | undefined;
  #isFull = false;
  /** Nothing of it has been drawn. */
  #isNew = false;
  /** What was in the last one that had to be read. */
  #video: Planes | undefined;
  #details: Planes | undefined;
  /** What the shader's `blocks` has. */
  #state = new Uint8Array();
  /** Which blocks have to be drawn, with 1 for each. */
  #isOld = new Uint8Array();
  #row = new ImageData(1, 1);
  /** The same, with a number for each pixel. */
  #pixels = new Uint32Array();

  constructor(canvas: OffscreenCanvas) {
    // Its pictures needn't wait for the rest of the page.
    const context = canvas.getContext("2d", { alpha: false, desynchronized: true });
    if (!context) {
      throw new Error("This browser can't draw");
    }
    this.#canvas = canvas;
    this.#context = context;
  }

  get hasDetails(): boolean {
    return this.#details !== undefined || this.#isFull;
  }

  /** Whatever moves has no color for each pixel, so it looks the same if the browser draws it, which
   * is much faster. The rest only gets sharper, and that can wait. */
  needsPlanes(state: Uint8Array): boolean {
    return (
      this.#details !== undefined
      && state.some((now, i) => now === 0 && (this.#isOld[i] !== 0 || this.#state[i] !== 0))
    );
  }

  setVideo({ frame, isFull }: Decoded, planes: Planes | undefined): void {
    this.#frame = frame;
    this.#isFull = isFull;
    this.#isNew = true;
    if (planes) {
      if (!this.#video || !compare(planes, this.#video, this.#isOld)) {
        this.#isOld.fill(1);
      }
      this.#video = planes;
    }
  }

  setDetails(planes: Planes | undefined): void {
    this.#details = planes;
    this.#isOld.fill(1);
  }

  setBlocks(state: Uint8Array): void {
    if (this.#state.length !== state.length) {
      this.#state = new Uint8Array(state.length);
      this.#isOld = new Uint8Array(state.length).fill(1);
    }
    state.forEach((now, i) => {
      if (now !== this.#state[i]) {
        this.#isOld[i] = 1;
      }
    });
    this.#state.set(state);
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
    this.#drawMoving(width, across);
    for (let top = 0, first = 0; top < height; top += SIDE, first += across) {
      const state = this.#state.subarray(first, first + across);
      const bottom = Math.min(top + SIDE, height);
      // The original pixels are there already.
      const wanted = state.map((state, i) => Number((state & 2) === 0 && this.#isOld[first + i] === 1));
      for (const [from, to] of runs(wanted)) {
        const left = from * SIDE;
        const right = Math.min(to * SIDE, width);
        convert(this.#pixels, this.#video!, this.#details, state, [top, bottom], [left, right]);
        this.#context.putImageData(this.#row, 0, top, left, 0, right - left, bottom - top);
      }
    }
    this.#isOld.fill(0);
  }

  /** Lets the browser draw whatever has no color for each pixel. */
  #drawMoving(width: number, across: number): void {
    const isWhole = this.#details === undefined;
    const wanted = this.#state.map((state, i) =>
      Number(
        (state & 2) === 0
        && (isWhole || (state & 1) !== 0)
        && (this.#isNew || this.#isOld[i] === 1),
      ),
    );
    this.#isNew = false;
    const count = wanted.reduce((sum, one) => sum + one, 0);
    if (count === 0) {
      return;
    }
    wanted.forEach((one, i) => (this.#isOld[i]! &= 1 - one));
    this.#context.save();
    if (count < wanted.length) {
      this.#context.beginPath();
      for (let first = 0, top = 0; first < wanted.length; first += across, top += SIDE) {
        for (const [from, to] of runs(wanted.subarray(first, first + across))) {
          this.#context.rect(from * SIDE, top, Math.min(to * SIDE, width) - from * SIDE, SIDE);
        }
      }
      this.#context.clip();
    }
    this.#context.drawImage(this.#frame!, 0, 0);
    this.#context.restore();
  }

  #resize(width: number, height: number): void {
    if (this.#canvas.width !== width || this.#canvas.height !== height) {
      this.#canvas.width = width;
      this.#canvas.height = height;
      this.#isOld.fill(1);
    }
    if (this.#row.width !== width) {
      this.#row = new ImageData(width, SIDE);
      this.#pixels = new Uint32Array(this.#row.data.buffer);
    }
  }
}
