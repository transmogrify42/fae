// Keeps the desktop's picture up to date.

import { SIDE, chosen, runs } from "./blocks.ts";
import { Format, type Picture } from "./messages.ts";
import type { Painter } from "./painter.ts";
import type { Strips } from "./strips.ts";
import { Video } from "./video.ts";

export class Pictures {
  #painter: Painter;
  #strips: Strips;
  #data: Video;
  #color: Video;
  #size = "";
  /** Which blocks show their original pixels, with 1 for each. */
  #exact = new Uint8Array();
  /** Something was damaged, so that only a whole picture can be right again. */
  #isLost = true;

  constructor(painter: Painter, strips: Strips) {
    this.#strips = strips;
    this.#painter = painter;
    this.#data = new Video((bytes) => painter.room(false, bytes));
    this.#color = new Video((bytes) => painter.room(true, bytes));
  }

  close(): void {
    this.#data.close();
    this.#color.close();
  }

  /** Returns whether it shows something new. Fails if something is damaged. Must not be
   * called again before it is done. `takeTurn` is called once it is ready, and says when to draw it. */
  async show(picture: Picture, takeTurn?: () => Promise<void>): Promise<boolean> {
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
    const [video, details] = await Promise.all([
      data.length > 0 ? this.#data.decode(data, picture.format === Format.AV1) : undefined,
      color.length > 0 ? this.#color.decode(color) : undefined,
    ]);
    if (whole || this.#size !== `${width} ${height}`) {
      this.#size = `${width} ${height}`;
      this.#exact = new Uint8Array(blocks);
    }
    if (details || whole) {
      this.#painter.setDetails(details);
    }
    const originals = picture.strips.map(({ row, blocks, pixels }) => {
      const covered = chosen(blocks.toUint8Array(), across);
      const places = runs(covered).map(([from, to]) => [from * SIDE, Math.min(to * SIDE, width)] as const);
      covered.forEach((isNew, i) => {
        this.#exact[row * across + i]! |= isNew;
      });
      return { row, places, pixels };
    });
    const wanted = chosen(exact, blocks);
    const state = chosen(picture.coarse.toUint8Array(), blocks);
    for (let i = 0; i < blocks; i++) {
      this.#exact[i]! &= wanted[i]!;
      state[i]! += this.#exact[i]! * 2;
    }
    if (video) {
      this.#painter.setVideo(video);
    }
    this.#painter.setBlocks(state, across);
    await takeTurn?.();
    // From here on, nothing waits. The browser could show half of it.
    for (const { row, places, pixels } of originals) {
      const rows = Math.min(height - row * SIDE, SIDE);
      const packed = places.reduce((sum, [left, right]) => sum + right - left, 0);
      const original = new ImageData(this.#strips.unpack(pixels.toUint8Array(), packed, rows), packed);
      this.#painter.setOriginal(original, row, places, [width, height]);
    }
    this.#painter.draw(width, height);
    this.#isLost = false;
    return true;
  }
}
