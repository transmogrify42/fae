// Decodes one of the two videos of a desktop.

/** Y, U and V, where the last two have a quarter of the pixels. */
export interface Planes {
  width: number;
  height: number;
  data: Uint8Array;
  /** Where each plane starts, and how many bytes from one row to the next. With only two, the
   * second one has U and V in turns. */
  layout: PlaneLayout[];
}

const SLICE = 1;
const WHOLE_SLICE = 5;
const SETTINGS = 7;

/** What decoders want to know about a video: its name for them, if it can start here. */
export function codec(data: Uint8Array): string | undefined {
  for (let i = 0; i + 6 < data.length; i++) {
    if (data[i] !== 0 || data[i + 1] !== 0 || data[i + 2] !== 1) {
      continue;
    }
    const kind = data[i + 3]! & 31;
    if (kind === SETTINGS) {
      const numbers = [...data.subarray(i + 4, i + 7)];
      return `avc1.${numbers.map((number) => number.toString(16).padStart(2, "0")).join("")}`;
    }
    if (kind === SLICE || kind === WHOLE_SLICE) {
      break;
    }
  }
  return undefined;
}

export class Video {
  #decoder: VideoDecoder | undefined;
  #codec = "";
  #count = 0;
  /** Where the next picture goes. */
  #waiting: { resolve: (frame: VideoFrame) => void; reject: (reason: unknown) => void } | undefined;
  #data = new Uint8Array();

  /** Must not be called again before it is done. Fails if something is damaged. */
  async decode(data: Uint8Array): Promise<Planes> {
    const start = codec(data);
    if (start !== undefined && (start !== this.#codec || this.#decoder?.state !== "configured")) {
      this.close();
      this.#open(start);
    }
    const decoder = this.#decoder;
    if (decoder?.state !== "configured") {
      throw new Error("The video doesn't start here");
    }
    const frame = await new Promise<VideoFrame>((resolve, reject) => {
      this.#waiting = { resolve, reject };
      const type = start === undefined ? "delta" : "key";
      decoder.decode(new EncodedVideoChunk({ type, timestamp: this.#count++, data }));
    });
    try {
      return await this.#read(frame);
    } finally {
      frame.close();
    }
  }

  close(): void {
    if (this.#decoder && this.#decoder.state !== "closed") {
      this.#decoder.close();
    }
    this.#decoder = undefined;
    this.#waiting?.reject(new Error("The connection has ended"));
    this.#waiting = undefined;
  }

  #open(codec: string): void {
    this.#codec = codec;
    this.#decoder = new VideoDecoder({
      output: (frame) => {
        const waiting = this.#waiting;
        this.#waiting = undefined;
        waiting ? waiting.resolve(frame) : frame.close();
      },
      error: (reason) => {
        this.#waiting?.reject(reason);
        this.#waiting = undefined;
      },
    });
    this.#decoder.configure({ codec, optimizeForLatency: true });
  }

  async #read(frame: VideoFrame): Promise<Planes> {
    if (frame.format !== "I420" && frame.format !== "NV12") {
      throw new Error(`This browser decodes video as ${frame.format}, which Fae can't use`);
    }
    const size = frame.allocationSize();
    if (this.#data.length !== size) {
      this.#data = new Uint8Array(size);
    }
    const layout = await frame.copyTo(this.#data);
    const { width, height } = frame.visibleRect!;
    return { width, height, data: this.#data, layout };
  }
}
