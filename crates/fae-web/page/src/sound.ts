// Lets the person hear the desktop, and the others in a call. Browsers only allow that after they have clicked or typed.

import type { ToWorker } from "./between.ts";
import { RATE } from "./playing.ts";

/** Where the page's script comes from, too. */
export const WORKLETS = "/speaker.js";

/** Whether this browser can do it. */
export const CAN_PLAY = "AudioDecoder" in globalThis && "AudioWorklet" in globalThis;

export class Sound {
  #tell: (message: ToWorker, transfer?: Transferable[]) => void;
  #context: AudioContext | undefined;
  /** Whether the person wants to hear the desktop, and may. */
  #isWanted = false;
  #isInCall = false;
  /** Everything is there that it takes. */
  #isReady = false;
  /** What the desktop has been told. */
  #listens = false;

  constructor(tell: (message: ToWorker, transfer?: Transferable[]) => void) {
    this.#tell = tell;
    for (const event of ["pointerup", "keydown"]) {
      addEventListener(event, () => this.#start(), { capture: true });
    }
  }

  set isWanted(isWanted: boolean) {
    this.#isWanted = isWanted;
    // Some browsers don't need a click for pages that people use often.
    this.#start();
    this.#say();
  }

  set isInCall(isInCall: boolean) {
    this.#isInCall = isInCall;
    this.#start();
  }

  /** The desktop knows nothing about this person yet. */
  sayAll(): void {
    this.#listens = false;
    this.#say();
  }

  /** The speakers rest while nothing can be heard. */
  set isPlaying(isPlaying: boolean) {
    void (isPlaying ? this.#context?.resume() : this.#context?.suspend());
  }

  #start(): void {
    if (!(this.#isWanted || this.#isInCall) || this.#context) {
      return;
    }
    // Before, it would only fail, and the browser would complain.
    if (navigator.userActivation && !navigator.userActivation.hasBeenActive) {
      return;
    }
    this.#context = new AudioContext({ sampleRate: RATE, latencyHint: "interactive" });
    void this.#connect(this.#context);
  }

  async #connect(context: AudioContext): Promise<void> {
    await context.audioWorklet.addModule(WORKLETS);
    const speaker = new AudioWorkletNode(context, "speaker", {
      numberOfInputs: 0,
      outputChannelCount: [2],
    });
    speaker.connect(context.destination);
    const { port1, port2 } = new MessageChannel();
    speaker.port.postMessage(port1, [port1]);
    this.#tell({ does: "play to", speaker: port2 }, [port2]);
    this.#isReady = true;
    this.#say();
  }

  #say(): void {
    const listens = this.#isWanted && this.#isReady;
    if (listens !== this.#listens) {
      this.#listens = listens;
      this.#tell({ does: "listen", isOn: listens });
    }
  }
}
