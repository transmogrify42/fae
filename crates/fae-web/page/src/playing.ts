// What has arrived and waits to be heard. This does the same as `playing.rs` in fae-sound, which
// the native client uses.

/** How many samples are in a second, and in a packet. */
export const RATE = 48_000;
export const FRAME = 480;

/** How much waits at first, and after the sound stopped because nothing came in time. All of
 * these are in samples. */
const START = 3 * FRAME;
const MOST_START = 15 * FRAME;

/** At its lowest, about this much should be left. */
const LEFT = FRAME;

/** Much more than that is thrown away, because catching up would take too long. */
const MUCH = 12 * FRAME;

/** How long it looks for the lowest. */
const LOOK = 2 * RATE;

/** Nobody hears it if some of this is missing. */
const QUIET = 0.001;

/** How much faster or slower it plays to get there. Nobody hears that. */
const CHANGE = 0.004;

/** A curve through four samples needs one before and two after. */
const BEFORE = 1;
const AFTER = 2;

/** Each sample has a number for the left and one for the right. */
export class Playing {
  /** Begins with what the curve still needs from before. */
  #waiting = new Float32Array(2 * RATE);
  #count = BEFORE;
  /** Where the next sample is. */
  #at = BEFORE;
  #speed = 1;
  /** The number of the next packet. */
  #next = -1;
  #isPlaying = false;
  /** It stopped because nothing came. That is nothing special if the other side was silent. */
  #hasStopped = false;
  #start = START;
  /** The least that was left since the last packet. It only counts once the next one is there,
   * because before silence everything gets played. */
  #leftNow = Infinity;
  /** The least of that lately, and for how long this looks already. */
  #lowest = Infinity;
  #looked = 0;
  /** How much more was left than necessary. */
  #extra = 0;

  /** Packets count on while there is silence, which isn't sent. */
  put(number: number, sound: Float32Array): void {
    if (number === this.#next && this.#hasStopped) {
      this.#start = Math.min((this.#start * 3) / 2, MOST_START);
      this.#lookAgain();
    } else if (number === this.#next) {
      this.#lowest = Math.min(this.#lowest, this.#leftNow);
    }
    this.#leftNow = Infinity;
    this.#next = number + 1;
    this.#hasStopped = false;
    // Nobody listened for a while, or a lot has come at once.
    if (this.#left > this.#start + MUCH) {
      this.#skip(this.#left - this.#start);
      this.#lookAgain();
    }
    if (this.#isPlaying && this.#extra >= FRAME && sound.every((one) => Math.abs(one) < QUIET)) {
      this.#extra -= FRAME;
      return;
    }
    this.#waiting.set(sound, 2 * this.#count);
    this.#count += sound.length / 2;
  }

  /** The next sound to play. It is silent as long as there is nothing. */
  take(left: Float32Array, right: Float32Array): void {
    if (!this.#isPlaying) {
      if (this.#left < this.#start) {
        left.fill(0);
        right.fill(0);
        return;
      }
      // It came while nothing was played, and would only make everything after it late.
      this.#skip(this.#left - this.#start);
      this.#isPlaying = true;
    }
    for (let i = 0; i < left.length; i++) {
      const isThere = this.#at + AFTER < this.#count;
      left[i] = isThere ? this.#sample(0) : 0;
      right[i] = isThere ? this.#sample(1) : 0;
      this.#at += isThere ? this.#speed : 0;
    }
    const hasRunDry = this.#at + AFTER >= this.#count;
    this.#skip(0);
    if (hasRunDry) {
      this.#isPlaying = false;
      this.#hasStopped = true;
      return;
    }
    this.#leftNow = Math.min(this.#leftNow, this.#left);
    this.#looked += left.length;
    if (this.#looked >= LOOK && this.#lowest < Infinity) {
      this.#keepUp();
      this.#lookAgain();
    }
  }

  get #left(): number {
    return this.#count - Math.floor(this.#at);
  }

  /** The samples have a curve through them, because it can play between two of them. */
  #sample(side: 0 | 1): number {
    const middle = Math.floor(this.#at);
    const past = this.#at - middle;
    const sound = this.#waiting;
    const from = 2 * middle + side;
    const b = sound[from]!;
    if (past === 0) {
      return b;
    }
    const a = sound[from - 2]!;
    const c = sound[from + 2]!;
    const d = sound[from + 4]!;
    return b + (past / 2) * (c - a + past * (2 * a - 5 * b + 4 * c - d + past * (3 * (b - c) + d - a)));
  }

  /** Forgets what has been played, and this much more. */
  #skip(samples: number): void {
    this.#at += samples;
    const used = Math.floor(this.#at) - BEFORE;
    this.#waiting.copyWithin(0, 2 * used, 2 * this.#count);
    this.#count -= used;
    this.#at -= used;
  }

  /** Sound cards aren't exact, and connections get better and worse. */
  #keepUp(): void {
    if (this.#lowest > LEFT + MUCH) {
      this.#skip(this.#lowest - LEFT);
    }
    this.#extra = Math.max(0, this.#lowest - LEFT);
    // It would have been enough to begin with less.
    this.#start = Math.max(START, this.#start - this.#extra);
    if (this.#lowest > LEFT + FRAME / 2) {
      this.#speed = 1 + CHANGE;
    } else if (this.#lowest < LEFT / 2) {
      this.#speed = 1 - CHANGE;
    } else {
      this.#speed = 1;
      // Then nothing has to be between two samples.
      this.#at = Math.round(this.#at);
    }
  }

  #lookAgain(): void {
    this.#lowest = Infinity;
    this.#looked = 0;
  }
}
