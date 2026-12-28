/** How many pictures the browser draws to find out how fast the screen is. */
const PICTURES = 40;
/** People move windows to other screens, and browsers don't say so. */
const PAUSE = 10_000;

/** How many pictures per second a screen shows, from the times at which some were drawn. */
export function rate(times: number[]): number | undefined {
  const all = times.slice(1).map((time, index) => time - times[index]!);
  all.sort((one, other) => one - other);
  const middle = all[all.length >> 1];
  if (!middle) {
    return undefined;
  }
  // Some browsers count in whole milliseconds, so only many together are exact. A picture that came too
  // late says nothing about the screen.
  const usual = all.filter((time) => time < middle * 1.5);
  const time = usual.reduce((sum, time) => sum + time, 0);
  return Math.round((usual.length * 1000) / time);
}

/** Tells how fast the screen is, now and whenever that changes. Not while nobody sees the page. */
export async function watchScreen(tell: (rate: number) => void): Promise<never> {
  let last = 0;
  for (;;) {
    const times: number[] = [];
    while (times.length <= PICTURES) {
      times.push(await new Promise(requestAnimationFrame));
    }
    const now = rate(times);
    // It is never quite the same.
    if (now && Math.abs(now - last) > last / 20) {
      last = now;
      tell(now);
    }
    await new Promise((done) => setTimeout(done, PAUSE));
  }
}

/** Screens that nobody sees show nothing. */
const LONGEST = 50;

/** Lets the screen show one picture before the next. Those that come at the same speed as the screen
 * shows them come a little early or late, and two at once would look like a stutter. */
export class Turns {
  #isTaken = false;
  #go: (() => void) | undefined;
  /** For how many milliseconds pictures have waited here. */
  waited = 0;

  async take(): Promise<void> {
    if (this.#isTaken) {
      const start = performance.now();
      await new Promise<void>((go) => {
        this.#go = go;
        setTimeout(go, LONGEST);
      });
      this.waited += performance.now() - start;
    }
    this.#isTaken = true;
    requestAnimationFrame(() => {
      this.#isTaken = false;
      this.#go?.();
    });
  }

  /** The one that waits is late. */
  hurry(): void {
    this.#go?.();
  }
}
