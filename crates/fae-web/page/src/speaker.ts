// Runs where the browser makes sound, so that nothing else can hold it up.

import { Playing } from "./playing.ts";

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
