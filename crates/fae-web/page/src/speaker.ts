// Runs where the browser plays and records sound, so that nothing else can hold it up.

import { FRAME, Playing } from "./playing.ts";

/** TypeScript doesn't know what there is only here. */
declare const registerProcessor: (name: string, kind: new () => AudioWorkletProcessor) => void;
declare class AudioWorkletProcessor {
  readonly port: MessagePort;
}

/** Sounds that can play at the same time: the desktop's, the voices of a call, and those of a call in a
 * recording. */
export type Lane = "desktop" | "call" | "recorded call";

/** One packet after it was decoded. */
export type Packet = { lane: Lane; number: number; sound: Float32Array };

registerProcessor(
  "speaker",
  class extends AudioWorkletProcessor {
    #lanes = new Map<Lane, Playing>();
    #left = new Float32Array();
    #right = new Float32Array();

    constructor() {
      super();
      // The worker sends what to play straight to here.
      this.port.onmessage = ({ data }: MessageEvent<MessagePort>) => {
        data.onmessage = ({ data: { lane, number, sound } }: MessageEvent<Packet>) => {
          const playing = this.#lanes.get(lane) ?? new Playing();
          this.#lanes.set(lane, playing);
          playing.put(number, sound);
        };
      };
    }

    process(_: Float32Array[][], [output]: Float32Array[][]): boolean {
      const [left, right] = [output![0]!, output![1]!];
      if (this.#left.length !== left.length) {
        this.#left = new Float32Array(left.length);
        this.#right = new Float32Array(left.length);
      }
      for (const playing of this.#lanes.values()) {
        playing.take(this.#left, this.#right);
        for (let i = 0; i < left.length; i++) {
          left[i]! += this.#left[i]!;
          right[i]! += this.#right[i]!;
        }
      }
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
