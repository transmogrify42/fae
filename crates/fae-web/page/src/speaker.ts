// Runs where the browser plays and records sound, so that nothing else can hold it up.

import { FRAME, Playing } from "./playing.ts";

/** TypeScript doesn't know what there is only here. */
declare const registerProcessor: (name: string, kind: new () => AudioWorkletProcessor) => void;
declare class AudioWorkletProcessor {
  readonly port: MessagePort;
}

/** One packet after it was decoded. */
export type Packet = { number: number; sound: Float32Array };

registerProcessor(
  "speaker",
  class extends AudioWorkletProcessor {
    #playing = new Playing();

    constructor() {
      super();
      // The worker sends what to play straight to here.
      this.port.onmessage = ({ data }: MessageEvent<MessagePort>) => {
        data.onmessage = ({ data }: MessageEvent<Packet>) => this.#playing.put(data.number, data.sound);
      };
    }

    process(_: Float32Array[][], [output]: Float32Array[][]): boolean {
      this.#playing.take(output![0]!, output![1]!);
      return true;
    }
  },
);

registerProcessor(
  "recorder",
  class extends AudioWorkletProcessor {
    #to: MessagePort | undefined;
    #sound = new Float32Array(FRAME);
    #filled = 0;

    constructor() {
      super();
      // The worker takes what it hears from here.
      this.port.onmessage = ({ data }: MessageEvent<MessagePort>) => (this.#to = data);
    }

    process([input]: Float32Array[][]): boolean {
      for (const sample of input?.[0] ?? []) {
        this.#sound[this.#filled++] = sample;
        if (this.#filled === FRAME) {
          this.#to?.postMessage(this.#sound, [this.#sound.buffer]);
          this.#sound = new Float32Array(FRAME);
          this.#filled = 0;
        }
      }
      return true;
    }
  },
);
