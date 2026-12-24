// Fits the camera's pictures to the connection.

/** How many of them may be on their way. This is a third of a second. */
export const ON_THE_WAY = 10;

/** In bits for each pixel and second. That is 2 Mbit/s at 1280 x 720. */
const BEST = 2.2;

/** The least of it, if the connection is slow. */
const LEAST = 0.1;

export class Rate {
  /** How much of the best rate to use, from 0 to 1. */
  share = 1;
  /** When that last changed, or was too much, in milliseconds. */
  #since: number;

  constructor(now: number) {
    this.#since = now;
  }

  /** `behind` is how many pictures haven't arrived yet. */
  follow(behind: number, now: number): void {
    const pause = now - this.#since;
    let share: number;
    if (behind >= ON_THE_WAY && pause > 1000) {
      share = this.share * 0.6;
    } else if (behind < ON_THE_WAY / 2 && pause > 10_000) {
      share = this.share * 1.4;
    } else {
      return;
    }
    this.#since = now;
    this.share = Math.min(1, Math.max(LEAST, share));
  }

  bits(pixels: number): number {
    return Math.round(pixels * BEST * this.share);
  }
}
