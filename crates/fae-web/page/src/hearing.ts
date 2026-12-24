// Decodes the desktop's sound, and gives it to what plays it.

import { FRAME, RATE } from "./playing.ts";
import type { Packet } from "./speaker.ts";

/** After this long without sound, the speakers aren't needed. */
const PAUSE = 5000;

/** How long a packet is, in microseconds. */
const LONG = (FRAME / RATE) * 1e6;

export class Hearing {
  #speaker: MessagePort | undefined;
  #decoder: AudioDecoder | undefined;
  #tell: (isPlaying: boolean) => void;
  #pausing: number | undefined;

  constructor(tell: (isPlaying: boolean) => void) {
    this.#tell = tell;
  }

  playTo(speaker: MessagePort): void {
    this.#speaker = speaker;
  }

  hear(number: number, packet: Uint8Array): void {
    if (!this.#speaker) {
      return;
    }
    if (this.#pausing === undefined) {
      this.#tell(true);
    }
    clearTimeout(this.#pausing);
    this.#pausing = setTimeout(() => {
      this.#pausing = undefined;
      this.#tell(false);
    }, PAUSE);
    // Something damaged closes it.
    if (this.#decoder?.state !== "configured") {
      this.#decoder = new AudioDecoder({
        output: (sound) => this.#play(sound),
        error: (reason) => console.warn("Can't decode sound:", reason),
      });
      this.#decoder.configure({ codec: "opus", sampleRate: RATE, numberOfChannels: 2 });
    }
    this.#decoder.decode(new EncodedAudioChunk({ type: "key", timestamp: number * LONG, data: packet }));
  }

  #play(decoded: AudioData): void {
    const sound = new Float32Array(2 * decoded.numberOfFrames);
    const side = new Float32Array(decoded.numberOfFrames);
    for (const planeIndex of [0, 1]) {
      decoded.copyTo(side, { planeIndex, format: "f32-planar" });
      side.forEach((sample, i) => (sound[2 * i + planeIndex] = sample));
    }
    const packet: Packet = { number: Math.round(decoded.timestamp / LONG), sound };
    decoded.close();
    this.#speaker?.postMessage(packet, [sound.buffer]);
  }
}
