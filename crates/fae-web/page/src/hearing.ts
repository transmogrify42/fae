// Decodes sound, and gives it to what plays it.

import { RATE } from "./playing.ts";
import type { Lane, Packet } from "./speaker.ts";

/** After this long without sound, the speakers aren't needed. */
const PAUSE = 5000;

export class Hearing {
  #speaker: MessagePort | undefined;
  #decoder: AudioDecoder | undefined;
  /** The numbers of the packets that it has. It gives them other times, as if none were missing. */
  #numbers: number[] = [];
  #lane: Lane;
  #tell: (isPlaying: boolean) => void;
  #pausing: number | undefined;

  constructor(lane: Lane, tell: (isPlaying: boolean) => void) {
    this.#lane = lane;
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
      this.#numbers = [];
      this.#decoder = new AudioDecoder({
        output: (sound) => this.#play(sound),
        error: (reason) => console.warn("Can't decode sound:", reason),
      });
      this.#decoder.configure({ codec: "opus", sampleRate: RATE, numberOfChannels: 2 });
    }
    this.#numbers.push(number);
    this.#decoder.decode(new EncodedAudioChunk({ type: "key", timestamp: 0, data: packet }));
  }

  #play(decoded: AudioData): void {
    const sound = new Float32Array(2 * decoded.numberOfFrames);
    const side = new Float32Array(decoded.numberOfFrames);
    for (const planeIndex of [0, 1]) {
      decoded.copyTo(side, { planeIndex, format: "f32-planar" });
      side.forEach((sample, i) => (sound[2 * i + planeIndex] = sample));
    }
    const packet: Packet = { lane: this.#lane, number: this.#numbers.shift()!, sound };
    decoded.close();
    this.#speaker?.postMessage(packet, [sound.buffer]);
  }
}
