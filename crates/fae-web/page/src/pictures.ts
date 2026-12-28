// Keeps the desktop's picture up to date.

import { SIDE, chosen, runs } from "./blocks.ts";
import { Format, type Picture } from "./messages.ts";
import type { Painter } from "./painter.ts";
import { type Decoded, Video } from "./video.ts";

/** Nothing moves if no picture comes for so many milliseconds. */
const STILL = 50;

export class Pictures {
  #painter: Painter;
  #data = new Video();
  #color = new Video();
  #last: Decoded | undefined;
  /** Whether the painter knows what is in it. */
  #isRead = false;
  #settling: Promise<void> | undefined;
  #timer: ReturnType<typeof setTimeout> | undefined;
  #size = "";
  /** Which blocks show their original pixels, with 1 for each. */
  #exact = new Uint8Array();
  /** Something was damaged, so that only a whole picture can be right again. */
  #isLost = true;

  constructor(painter: Painter) {
    this.#painter = painter;
  }

  close(): void {
    clearTimeout(this.#timer);
    this.#last = undefined;
    this.#data.close();
    this.#color.close();
  }

  /** Returns whether it shows something new. Fails if something is damaged. Must not be
   * called again before it is done. */
  async show(picture: Picture): Promise<boolean> {
    clearTimeout(this.#timer);
    await this.#settling;
    if (this.#isLost && !picture.whole) {
      return false;
    }
    this.#isLost = true;
    const [data, color, exact] = [picture.data, picture.color, picture.exact].map((part) =>
      part.toUint8Array(),
    ) as [Uint8Array, Uint8Array, Uint8Array];
    const { width, height, whole } = picture;
    const across = Math.ceil(width / SIDE);
    const blocks = across * Math.ceil(height / SIDE);
    // Nothing is drawn before all of them are there. Decoding one doesn't have to wait for
    // the other.
    const [video, details, strips] = await Promise.all([
      data.length > 0 ? this.#data.decode(data, picture.format === Format.AV1) : undefined,
      color.length > 0 ? this.#color.decode(color) : undefined,
      Promise.all(
        [...picture.strips].map(async (strip) => ({
          row: strip.row,
          blocks: chosen(strip.blocks.toUint8Array(), across),
          pixels: await createImageBitmap(
            new Blob([strip.pixels.toUint8Array().slice()], { type: "image/png" }),
            { premultiplyAlpha: "none", colorSpaceConversion: "none" },
          ),
        })),
      ),
    ]);
    if (whole || this.#size !== `${width} ${height}`) {
      this.#size = `${width} ${height}`;
      this.#exact = new Uint8Array(blocks);
    }
    if (details || whole) {
      this.#painter.setDetails(await details?.read());
    }
    for (const strip of strips) {
      this.#painter.setOriginal(strip.pixels, strip.row, runs(strip.blocks), [width, height]);
      strip.pixels.close();
      strip.blocks.forEach((isNew, i) => {
        this.#exact[strip.row * across + i]! |= isNew;
      });
    }
    const wanted = chosen(exact, blocks);
    const state = chosen(picture.coarse.toUint8Array(), blocks);
    for (let i = 0; i < blocks; i++) {
      this.#exact[i]! &= wanted[i]!;
      state[i]! += this.#exact[i]! * 2;
    }
    if (video) {
      this.#last = video;
      this.#isRead = false;
    }
    const isNeeded = !this.#isRead && this.#painter.needsPlanes(state);
    if (this.#last && (video || isNeeded)) {
      this.#painter.setVideo(this.#last, isNeeded ? await this.#last.read() : undefined);
      this.#isRead = isNeeded;
    }
    this.#painter.setBlocks(state, across);
    this.#painter.draw(width, height);
    this.#isLost = false;
    if (!this.#isRead) {
      this.#timer = setTimeout(() => {
        this.#settling = this.#settle(width, height).catch(() => {});
      }, STILL);
    }
    return true;
  }

  /** Shows what has only become sharper. */
  async #settle(width: number, height: number): Promise<void> {
    if (this.#last) {
      this.#painter.setVideo(this.#last, await this.#last.read());
      this.#painter.draw(width, height);
      this.#isRead = true;
    }
  }
}
