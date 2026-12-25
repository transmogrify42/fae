// Lets apps in the desktop see this person.

import type { ToWorker } from "./between.ts";
import { Device } from "./device.ts";
import { CAN_FILM, Filming } from "./filming.ts";

/** Larger ones would take much of the connection. The desktop makes them as large as needed. */
const LARGEST = { width: 1280, height: 720 };
const FRAMES_PER_SECOND = 30;

export class Camera extends Device {
  protected readonly isPossible = CAN_FILM;
  #filming: Filming;
  /** What the app wants. */
  #size = LARGEST;

  constructor(tell: (message: ToWorker, transfer?: Transferable[]) => void) {
    super("camera");
    this.#filming = new Filming(LARGEST, FRAMES_PER_SECOND, (filmed) =>
      tell({ does: "film", ...filmed }, [filmed.data.buffer]),
    );
  }

  protected get wish(): MediaStreamConstraints {
    const { width, height } = this.#size;
    const frameRate = { ideal: FRAMES_PER_SECOND, max: FRAMES_PER_SECOND };
    return { video: { width: { ideal: width }, height: { ideal: height }, frameRate } };
  }

  /** What an app wants. That also comes again after the connection was lost. */
  want(app: string, size: { width: number; height: number }): void {
    this.#filming.startOver();
    const width = Math.min(size.width, LARGEST.width);
    const height = Math.min(size.height, LARGEST.height);
    if (width > 0 && (width !== this.#size.width || height !== this.#size.height)) {
      this.#size = { width, height };
      this.restart();
    }
    this.app = app;
  }

  hasArrived(number: number): void {
    this.#filming.hasArrived(number);
  }

  protected use(stream: MediaStream, isOver: () => boolean): Promise<void> {
    return this.#filming.run(stream, isOver);
  }
}
