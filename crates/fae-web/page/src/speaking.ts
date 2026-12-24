// Encodes what the microphone hears, for the desktop's apps.

import { FRAME, RATE } from "./playing.ts";

/** Plenty for a voice. */
const BITS_PER_SECOND = 64_000;

export class Speaking {
  #encoder: AudioEncoder | undefined;
  #number = 0;
  #send: (number: number, packet: Uint8Array) => void;

  constructor(send: (number: number, packet: Uint8Array) => void) {
    this.#send = send;
  }

  /** `from` is where it comes from, 10 ms at a time. */
  listenTo(from: MessagePort): void {
    // The last one has gone quiet.
    from.onmessage = ({ data }: MessageEvent<Float32Array<ArrayBuffer>>) => this.#encode(data);
  }

  #encode(sound: Float32Array<ArrayBuffer>): void {
    if (this.#encoder?.state !== "configured") {
      this.#encoder = new AudioEncoder({
        output: (packet) => {
          const data = new Uint8Array(packet.byteLength);
          packet.copyTo(data);
          this.#send(this.#number++, data);
        },
        error: (reason) => console.warn("Can't encode sound:", reason),
      });
      this.#encoder.configure({
        codec: "opus",
        sampleRate: RATE,
        numberOfChannels: 1,
        bitrate: BITS_PER_SECOND,
        opus: { frameDuration: (FRAME / RATE) * 1e6, application: "lowdelay" },
      } as AudioEncoderConfig);
    }
    const data = new AudioData({
      format: "f32-planar",
      sampleRate: RATE,
      numberOfFrames: FRAME,
      numberOfChannels: 1,
      timestamp: (this.#number * FRAME * 1e6) / RATE,
      data: sound,
    });
    this.#encoder.encode(data);
    data.close();
  }
}
