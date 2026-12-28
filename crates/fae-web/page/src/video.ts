// Decodes one of the two videos of a desktop.

/** Y, U and V, where the last two have a quarter of the pixels unless they are full. */
export interface Planes {
  width: number;
  height: number;
  isFull: boolean;
  data: Uint8Array;
  /** Where each plane starts, and how many bytes from one row to the next. With only two, the
   * second one has U and V in turns. */
  layout: PlaneLayout[];
}

/** A picture that is only there until the next one has been decoded. */
export interface Decoded {
  frame: VideoFrame;
  isFull: boolean;
  /** Reading what is in it takes a while. */
  read: () => Promise<Planes>;
}

const SLICE = 1;
const WHOLE_SLICE = 5;
const SETTINGS = 7;

/** The part of AV1 that is only where a video can start. */
const SEQUENCE = 1;

/** What decoders want to know about AV1: its name for them, if it can start here. */
export function codecOfAv1(data: Uint8Array): string | undefined {
  // Each part starts with what it is, and how long it is in groups of seven bits.
  for (let i = 0; i + 1 < data.length; ) {
    const kind = (data[i]! >> 3) & 15;
    i += (data[i]! & 4) !== 0 ? 2 : 1;
    let length = 0;
    for (let shift = 0; ; shift += 7) {
      const next = data[i++] ?? 0;
      length += (next & 127) << shift;
      if (next < 128) {
        break;
      }
    }
    if (kind === SEQUENCE) {
      const bits = [...data.subarray(i, i + 4)].reduce((bits, byte) => bits * 256 + byte, 0);
      const profile = bits >>> 29;
      // Between it and the level are 21 bits about what Fae never uses.
      const level = (bits >>> 3) & 31;
      const isHigh = level > 7 && ((bits >>> 2) & 1) !== 0;
      return `av01.${profile}.${String(level).padStart(2, "0")}${isHigh ? "H" : "M"}.08`;
    }
    i += length;
  }
  return undefined;
}

/** Whether this browser decodes AV1 with a color for each pixel. */
export async function decodesAv1(): Promise<boolean> {
  try {
    const answer = await VideoDecoder.isConfigSupported({ codec: "av01.1.13M.08" });
    return answer.supported === true;
  } catch {
    return false;
  }
}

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
 * take 2 of 255, because browsers repeat U and V for each pixel unless they are full. */
export function planes(
  pixels: Uint8Array,
  { offset, stride }: PlaneLayout,
  red: number,
  width: number,
  height: number,
  data: Uint8Array,
  isFull = false,
): PlaneLayout[] {
  const step = isFull ? 1 : 2;
  const [across, down] = [Math.ceil(width / step), Math.ceil(height / step)];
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
    let at = offset + step * y * stride;
    for (let x = 0; x < across; x++, to++, at += 4 * step) {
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
  /** When the last one was decoded, in microseconds. Each has another time. */
  #time = 0;
  /** Where the next picture goes. */
  #waiting: { resolve: (frame: VideoFrame) => void; reject: (reason: unknown) => void } | undefined;
  #data = new Uint8Array();
  /** The one before, so that it can still be compared. */
  #before = new Uint8Array();
  #frame: VideoFrame | undefined;
  /** For browsers that only give colors. */
  #planes = new Uint8Array();

  /** Must not be called again before it is done. Fails if something is damaged. */
  async decode(data: Uint8Array, isAv1 = false): Promise<Decoded> {
    const start = isAv1 ? codecOfAv1(data) : codec(data);
    if (start !== undefined && (start !== this.#codec || this.#decoder?.state !== "configured")) {
      this.close();
      this.#open(start);
    }
    const decoder = this.#decoder;
    if (decoder?.state !== "configured") {
      throw new Error("The video doesn't start here");
    }
    const timestamp = Math.max(this.#time + 1, Math.round(performance.now() * 1000));
    this.#time = timestamp;
    const frame = await new Promise<VideoFrame>((resolve, reject) => {
      this.#waiting = { resolve, reject };
      const type = start === undefined ? "delta" : "key";
      decoder.decode(new EncodedVideoChunk({ type, timestamp, data }));
    });
    this.#frame?.close();
    this.#frame = frame;
    return { frame, isFull: isAv1, read: () => this.#read(frame, isAv1) };
  }

  close(): void {
    if (this.#decoder && this.#decoder.state !== "closed") {
      this.#decoder.close();
    }
    this.#decoder = undefined;
    this.#frame?.close();
    this.#frame = undefined;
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

  /** Fae's AV1 is always full. */
  async #read(frame: VideoFrame, isFull: boolean): Promise<Planes> {
    const red = RED[String(frame.format)];
    const kinds = isFull ? ["I444"] : ["I420", "NV12"];
    if (!kinds.includes(String(frame.format)) && red === undefined) {
      throw new Error(`This browser decodes video as ${frame.format}, which Fae can't use`);
    }
    [this.#data, this.#before] = [this.#before, this.#data];
    const size = frame.allocationSize();
    if (this.#data.length !== size) {
      this.#data = new Uint8Array(size);
    }
    const layout = await frame.copyTo(this.#data);
    const { width, height } = frame.visibleRect!;
    if (red === undefined) {
      return { width, height, isFull, data: this.#data, layout };
    }
    const step = isFull ? 1 : 2;
    const length = width * height + 2 * Math.ceil(width / step) * Math.ceil(height / step);
    if (this.#planes.length !== length) {
      this.#planes = new Uint8Array(length);
    }
    const made = planes(this.#data, layout[0]!, red, width, height, this.#planes, isFull);
    return { width, height, isFull, data: this.#planes, layout: made };
  }
}
