// What the crate fae-canvas does for the page, as WebAssembly: it unpacks the original pixels of the
// desktop, and works out colors where there is no GPU.

export interface Exports {
  memory: WebAssembly.Memory;
  /** Returns where so many bytes of a packed strip have to go. */
  room(bytes: number): number;
  /** Returns where the pixels are, or 0 if the strip is damaged. */
  unpack(width: number, height: number): number;
  /** Starts something that works out colors, until `end` gets the number that this returns. */
  begin(): number;
  end(canvas: number): void;
  /** Returns where so many bytes of the next picture have to go. */
  room_for(canvas: number, isDetails: boolean, bytes: number): number;
  /** Says what is there, with where Y, U and V begin and their bytes per row. `step` is 2 if U and V take
   * turns. Returns 0 if that can't be right. */
  set(
    canvas: number,
    isDetails: boolean,
    width: number,
    height: number,
    isFull: boolean,
    step: number,
    ...planes: number[]
  ): number;
  forget_details(canvas: number): void;
  /** Says what so many blocks show, with a byte for each where `room` said. */
  set_blocks(canvas: number, blocks: number): void;
  /** Works out what has changed in so many rows of blocks. Returns where a byte for each block of them says
   * whether it is new, with 1. */
  draw(canvas: number, first: number, rows: number): number;
  /** Returns where the pixels of those rows are. */
  pixels(canvas: number): number;
}

export type Pixels = Uint8ClampedArray<ArrayBuffer>;

export class Strips {
  readonly exports: Exports;

  private constructor(exports: Exports) {
    this.exports = exports;
  }

  static async load(code: BufferSource | Response | Promise<Response>): Promise<Strips> {
    const { instance } = ArrayBuffer.isView(code) || code instanceof ArrayBuffer
      ? await WebAssembly.instantiate(code)
      : await WebAssembly.instantiateStreaming(code);
    return new Strips(instance.exports as unknown as Exports);
  }

  /** Red, green, blue and 255 for each pixel, until this is called again. Fails if it is damaged. */
  unpack(packed: Uint8Array, width: number, height: number): Pixels {
    const { memory, room, unpack } = this.exports;
    // It can move when it grows.
    const to = room(packed.length);
    new Uint8Array(memory.buffer).set(packed, to);
    const pixels = unpack(width, height);
    if (pixels === 0) {
      throw new Error("The original pixels are damaged");
    }
    return new Uint8ClampedArray(memory.buffer as ArrayBuffer, pixels, width * height * 4);
  }
}
