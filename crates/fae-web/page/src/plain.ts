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

/** With fewer blocks than one in this many, the canvas alone is faster than with a video below it. */
const FEW = 8;

/** What moves waits for its hole once the video below has got so many pictures in a row. */
const STEADY = 3;

/** Pages that nobody sees draw nothing, so nothing waits longer for that, in milliseconds. */
const LONGEST = 50;

/** The canvas counts as empty after so many pictures in which it had nothing. */
const EMPTY = 20;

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

  /** To the video element below the canvas, which takes much less work to draw. */
  #below: WritableStreamDefaultWriter<VideoFrame> | undefined;
  /** The time of the picture that it shows, in microseconds. It can be several behind. */
  #shown = -1;
  /** Where the canvas has a hole, with 1 for each block. */
  #isOpen = new Uint8Array();
  /** How many pictures in a row the video has got. */
  #given = 0;
  /** The time of the last one it has got, and the same or later for what the desktop shows now. */
  #last = 0;
  #newest = 0;
  /** From which time on the video is as new as what the canvas last drew, now and for each block. Before
   * that, a hole would bring back something older. */
  #now = 0;
  #since = new Float64Array();
  /** Some of the next picture is here, but not all. */
  #isChanging = false;
  /** Until the screen has the newest holes. Pictures for the video wait for that. */
  #cleared: Promise<void> | undefined;
  /** Which blocks need a hole as soon as the video is new enough, with 1 for each. */
  #waits = new Uint8Array();
  /** The time of the picture with a sharp block that still has to be drawn, or 0. Drawn before the video
   * shows that picture, it would be ahead of what is around it. */
  #sharpAt = new Float64Array();
  /** Which blocks look different from when they were drawn. The others only get a better color. */
  #differs = new Uint8Array();
  /** For how many pictures the canvas has had nothing. */
  #empty = 0;

  constructor(canvas: OffscreenCanvas, below?: WritableStream<VideoFrame>) {
    this.#below = below?.getWriter();
    // Its pictures needn't wait for the rest of the page.
    const context = canvas.getContext("2d", { alpha: below !== undefined, desynchronized: true });
    if (!context) {
      throw new Error("This browser can't draw");
    }
    this.#canvas = canvas;
    this.#context = context;
  }

  get isEmpty(): boolean {
    return this.#empty >= EMPTY;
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
      const changed = new Uint8Array(this.#isOld.length);
      if (!this.#video || !compare(planes, this.#video, changed)) {
        changed.fill(1);
      }
      changed.forEach((has, i) => {
        if (has) {
          this.#isOld[i] = 1;
          this.#differs[i] = 1;
          this.#sharpAt[i] = 0;
        }
      });
      this.#video = planes;
    }
  }

  setDetails(planes: Planes | undefined): void {
    this.#isChanging = true;
    this.#details = planes;
    this.#isOld.fill(1);
  }

  setBlocks(state: Uint8Array): void {
    if (this.#state.length !== state.length) {
      this.#state = new Uint8Array(state.length);
      this.#isOld = new Uint8Array(state.length).fill(1);
      this.#isOpen = new Uint8Array(state.length);
      this.#since = new Float64Array(state.length);
      this.#sharpAt = new Float64Array(state.length);
      this.#differs = new Uint8Array(state.length).fill(1);
      this.#waits = new Uint8Array(state.length);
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
    isNew: boolean,
  ): void {
    this.#resize(width, height);
    if (isNew) {
      this.#newest = this.#last + 1;
    }
    const top = row * SIDE;
    const first = row * Math.ceil(width / SIDE);
    let skipped = 0;
    for (const [left, right] of places) {
      this.#context.putImageData(strip, left - skipped, top, skipped, 0, right - left, strip.height);
      const [from, to] = [first + left / SIDE, first + Math.ceil(right / SIDE)];
      if (isNew) {
        this.#close(from, to);
      } else {
        this.#isOpen.fill(0, from, to);
      }
      skipped += right - left;
    }
  }

  draw(width: number, height: number, isStill = false): void {
    this.#resize(width, height);
    const across = Math.ceil(width / SIDE);
    if (isStill) {
      this.#now = this.#newest;
    }
    const waiting = this.#drawMoving(width, across, isStill);
    this.#drawSharp(width, height, waiting, isStill);
    this.#isOld.set(waiting);
    this.#isChanging = false;
    // What comes until the video gets the next one is newer than all it has.
    this.#now = this.#last + 1;
    this.#empty = this.#isOpen.includes(0) ? 0 : this.#empty + 1;
  }

  /** Draws those that have a color for each pixel. Adds to `waiting` which ones have to wait. */
  #drawSharp(width: number, height: number, waiting: Uint8Array, isStill = false): void {
    const across = Math.ceil(width / SIDE);
    const isBelow = !isStill && this.#isOpen.includes(1);
    for (let top = 0, first = 0; top < height; top += SIDE, first += across) {
      const state = this.#state.subarray(first, first + across);
      const bottom = Math.min(top + SIDE, height);
      // The original pixels are there already.
      const wanted = state.map((state, i) => {
        const block = first + i;
        if ((state & 2) !== 0 || this.#isOld[block]! <= waiting[block]!) {
          this.#sharpAt[block] = 0;
          return 0;
        }
        this.#sharpAt[block] ||= this.#now;
        const isLikeBefore = this.#isOpen[block] === 0 && this.#differs[block] === 0;
        if (isBelow && !isLikeBefore && this.#shown < this.#sharpAt[block]!) {
          waiting[block] = 1;
          return 0;
        }
        return 1;
      });
      for (const [from, to] of runs(wanted)) {
        const left = from * SIDE;
        const right = Math.min(to * SIDE, width);
        convert(this.#pixels, this.#video!, this.#details, state, [top, bottom], [left, right]);
        this.#context.putImageData(this.#row, 0, top, left, 0, right - left, bottom - top);
        this.#isOpen.fill(0, first + from, first + to);
        for (let block = first + from; block < first + to; block++) {
          if (this.#differs[block] === 1) {
            this.#since[block] = this.#sharpAt[block]!;
            this.#differs[block] = 0;
          }
          this.#sharpAt[block] = 0;
          this.#isOld[block] = 0;
        }
      }
    }
  }

  belowIsShown(time: number): void {
    this.#shown = time;
    // With the next picture, these would be behind what is around them.
    this.#openThose(this.#waits);
    if (!this.#isChanging && this.#sharpAt.some((at) => at > 0 && at <= time)) {
      this.#drawSharp(this.#canvas.width, this.#canvas.height, this.#waits.slice());
    }
  }

  /** The canvas has drawn these blocks. */
  #close(from: number, to: number): void {
    this.#isOpen.fill(0, from, to);
    this.#since.fill(this.#now, from, to);
  }

  /** Returns which blocks have to wait. */
  #drawMoving(width: number, across: number, isStill: boolean): Uint8Array {
    this.#waits.fill(0);
    const isWhole = this.#details === undefined;
    const wanted = this.#state.map((state, i) =>
      Number(
        (state & 2) === 0
        && (isWhole || (state & 1) !== 0)
        && (this.#isNew || this.#isOld[i] === 1),
      ),
    );
    if (this.#isNew && !isStill) {
      this.#open(wanted);
    } else {
      // The video below doesn't have what came without it.
      this.#given = 0;
    }
    this.#isNew = false;
    // Whatever only begins to move gets its hole soon, and waits for that.
    const closed = wanted.map((one, i) => one & (1 - this.#isOpen[i]!));
    const none = new Uint8Array(wanted.length);
    // Drawn now, they would be ahead of what the video shows elsewhere.
    const waits = !isStill && (this.#given >= STEADY || (this.#given > 0 && this.#isOpen.includes(1)));
    const [drawn, waiting] = waits ? [none, closed] : [closed, none];
    this.#waits.set(waiting);
    wanted.forEach((one, i) => (this.#isOld[i]! &= 1 - one));
    waiting.forEach((one, i) => (this.#isOld[i]! |= one));
    drawn.forEach((one, i) => one && (this.#since[i] = this.#now));
    const count = drawn.reduce((sum, one) => sum + one, 0);
    if (count === 0) {
      return waiting;
    }
    this.#context.save();
    if (count < drawn.length) {
      this.#context.beginPath();
      for (let first = 0, top = 0; first < drawn.length; first += across, top += SIDE) {
        for (const [from, to] of runs(drawn.subarray(first, first + across))) {
          this.#context.rect(from * SIDE, top, Math.min(to * SIDE, width) - from * SIDE, SIDE);
        }
      }
      this.#context.clip();
    }
    this.#context.drawImage(this.#frame!, 0, 0);
    this.#context.restore();
    return waiting;
  }

  /** Gives a new picture to the video below, and makes holes where that is enough. */
  #open(moving: Uint8Array): void {
    const count = moving.reduce((sum, one) => sum + one, 0);
    if (!this.#below || (count * FEW < moving.length && !this.#isOpen.includes(1))) {
      this.#given = 0;
      this.#newest = this.#last + 1;
      return;
    }
    const frame = this.#frame!.clone();
    this.#now = this.#last = this.#newest = frame.timestamp;
    this.#given += Number(this.#shown >= 0);
    const hasNew = (this.#given >= STEADY || this.#isOpen.includes(1)) && this.#openThose(moving);
    if (hasNew) {
      // The browser could show the video first, and then what is still in the canvas would be behind.
      this.#cleared = new Promise((go) => {
        requestAnimationFrame(() => go());
        setTimeout(go, LONGEST);
      });
    }
    const below = this.#below;
    const give = () => {
      below.write(frame).catch(() => frame.close());
    };
    if (this.#cleared) {
      const cleared = this.#cleared.then(give);
      this.#cleared = cleared;
      cleared.then(() => {
        if (this.#cleared === cleared) {
          this.#cleared = undefined;
        }
      });
    } else {
      give();
    }
  }

  /** Makes holes at these blocks where the video isn't behind the canvas. Returns whether there are any. */
  #openThose(wanted: Uint8Array): boolean {
    const opens = wanted.map((one, i) =>
      Number(one === 1 && this.#isOpen[i] === 0 && this.#shown >= this.#since[i]!),
    );
    const width = this.#canvas.width;
    const across = Math.ceil(width / SIDE);
    for (let first = 0, top = 0; first < opens.length; first += across, top += SIDE) {
      for (const [from, to] of runs(opens.subarray(first, first + across))) {
        this.#context.clearRect(from * SIDE, top, Math.min(to * SIDE, width) - from * SIDE, SIDE);
        this.#isOpen.fill(1, first + from, first + to);
        this.#isOld.fill(0, first + from, first + to);
      }
    }
    return opens.includes(1);
  }

  #resize(width: number, height: number): void {
    if (this.#canvas.width !== width || this.#canvas.height !== height) {
      this.#canvas.width = width;
      this.#canvas.height = height;
      this.#isOld.fill(1);
      this.#isOpen.fill(0);
      this.#given = 0;
    }
    if (this.#row.width !== width) {
      this.#row = new ImageData(width, SIDE);
      this.#pixels = new Uint32Array(this.#row.data.buffer);
    }
  }
}
