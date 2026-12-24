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

/** Where red is in the pixels of a browser that has turned the video into colors, as Firefox does. */
const RED: Partial<Record<string, number>> = { RGBX: 0, RGBA: 0, BGRX: 2, BGRA: 2 };

/** Makes Y, U and V out of colors again. All but the most extreme ones are what they were, give or
 * take 2 of 255, because browsers repeat U and V for each pixel. */
export function planes(
  pixels: Uint8Array,
  { offset, stride }: PlaneLayout,
  red: number,
  width: number,
  height: number,
  data: Uint8Array,
): PlaneLayout[] {
  const [across, down] = [Math.ceil(width / 2), Math.ceil(height / 2)];
  const [blue, startOfU] = [2 - red, width * height];
  const startOfV = startOfU + across * down;
  // BT.709 with limited range, in parts of 65536.
  for (let y = 0, to = 0; y < height; y++) {
    let at = offset + y * stride;
    for (let x = 0; x < width; x++, at += 4) {
      data[to++] =
        (11966 * pixels[at + red]! + 40254 * pixels[at + 1]! + 4064 * pixels[at + blue]! + 1081344)
        >> 16;
    }
  }
  for (let y = 0, to = 0; y < down; y++) {
    let at = offset + 2 * y * stride;
    for (let x = 0; x < across; x++, to++, at += 8) {
      const [r, g, b] = [pixels[at + red]!, pixels[at + 1]!, pixels[at + blue]!];
      data[startOfU + to] = (28784 * b - 6596 * r - 22188 * g + 8421376) >> 16;
      data[startOfV + to] = (28784 * r - 26145 * g - 2639 * b + 8421376) >> 16;
    }
  }
  return [
    { offset: 0, stride: width },
    { offset: startOfU, stride: across },
    { offset: startOfV, stride: across },
  ];
}

export class Video {
  #decoder: VideoDecoder | undefined;
  #codec = "";
  #count = 0;
  /** Where the next picture goes. */
  #waiting: { resolve: (frame: VideoFrame) => void; reject: (reason: unknown) => void } | undefined;
  #data = new Uint8Array();
  /** For browsers that only give colors. */
  #planes = new Uint8Array();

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
    const red = RED[String(frame.format)];
    if (frame.format !== "I420" && frame.format !== "NV12" && red === undefined) {
      throw new Error(`This browser decodes video as ${frame.format}, which Fae can't use`);
    }
    const size = frame.allocationSize();
    if (this.#data.length !== size) {
      this.#data = new Uint8Array(size);
    }
    const layout = await frame.copyTo(this.#data);
    const { width, height } = frame.visibleRect!;
    if (red === undefined) {
      return { width, height, data: this.#data, layout };
    }
    const length = width * height + 2 * Math.ceil(width / 2) * Math.ceil(height / 2);
    if (this.#planes.length !== length) {
      this.#planes = new Uint8Array(length);
    }
    const made = planes(this.#data, layout[0]!, red, width, height, this.#planes);
    return { width, height, data: this.#planes, layout: made };
  }
}
