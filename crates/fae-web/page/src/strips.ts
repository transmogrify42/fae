// Unpacks the original pixels of the desktop. The crate fae-strips does that, as WebAssembly.

interface Exports {
  memory: WebAssembly.Memory;
  /** Returns where so many bytes of a packed strip have to go. */
  room(bytes: number): number;
  /** Returns where the pixels are, or 0 if the strip is damaged. */
  unpack(width: number, height: number): number;
}

export type Pixels = Uint8ClampedArray<ArrayBuffer>;

export class Strips {
  #exports: Exports;

  private constructor(exports: Exports) {
    this.#exports = exports;
  }

  static async load(code: BufferSource | Response | Promise<Response>): Promise<Strips> {
    const { instance } = ArrayBuffer.isView(code) || code instanceof ArrayBuffer
      ? await WebAssembly.instantiate(code)
      : await WebAssembly.instantiateStreaming(code);
    return new Strips(instance.exports as unknown as Exports);
  }

  /** Red, green, blue and 255 for each pixel, until this is called again. Fails if it is damaged. */
  unpack(packed: Uint8Array, width: number, height: number): Pixels {
    const { memory, room, unpack } = this.#exports;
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
