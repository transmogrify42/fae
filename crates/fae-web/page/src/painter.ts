// Puts the two videos and the original pixels together, and draws them.

import { SIDE } from "./blocks.ts";
import { PlainPainter } from "./plain.ts";
import type { Decoded, Planes } from "./video.ts";

const CORNER = `#version 300 es
// One triangle that is large enough to cover everything.
void main() {
  vec2 place = vec2(gl_VertexID << 1 & 2, gl_VertexID & 2);
  gl_Position = vec4(place * 2.0 - 1.0, 0.0, 1.0);
}`;

const COLOR = `#version 300 es
precision highp float;
uniform sampler2D luma, blue, red;
// The second video. The schema says what it has where, under Picture.color.
uniform sampler2D places, blueDiagonal, redDiagonal;
// The original pixels of blocks that are still.
uniform sampler2D original;
// For each block, 1 if its color is out of date, plus 2 if it shows the original.
uniform highp usampler2D blocks;
uniform bool hasDetails;
// Whether U and V share a texture, in both videos.
uniform bvec2 isShared;
// Whether the first video has a U and V for each pixel.
uniform bool isFull;
uniform ivec2 size;
out vec4 color;

float value(sampler2D plane, ivec2 at, int channel) {
  return round(texelFetch(plane, at, 0)[channel] * 255.0);
}

void main() {
  ivec2 at = ivec2(gl_FragCoord.x, float(size.y) - gl_FragCoord.y);
  uint block = texelFetch(blocks, at / ${SIDE}, 0).r;
  if ((block & 2u) != 0u) {
    color = vec4(texelFetch(original, at, 0).rgb, 1.0);
    return;
  }
  ivec2 pair = at / 2;
  ivec2 place = isFull ? at : pair;
  vec2 uv = vec2(value(blue, place, 0), value(red, place, isShared.x ? 1 : 0));
  if (hasDetails && (block & 1u) == 0u) {
    ivec2 middle = size / 2;
    ivec2 right = pair + ivec2(middle.x, 0), below = ivec2(0, middle.y);
    vec2 across = vec2(value(places, pair, 0), value(places, right, 0)) - 128.0;
    vec2 down = vec2(value(places, pair + below, 0), value(places, right + below, 0)) - 128.0;
    vec2 diagonal = vec2(
      value(blueDiagonal, pair, 0),
      value(redDiagonal, pair, isShared.y ? 1 : 0)
    ) - 128.0;
    vec2 side = vec2(1 - 2 * (at & 1));
    uv = clamp(uv + side.x * across + side.y * down + side.x * side.y * diagonal, 0.0, 255.0);
  }
  // From BT.709 with limited range to red, green and blue.
  float y = (value(luma, at, 0) - 16.0) / 219.0;
  uv = (uv - 128.0) / 224.0;
  color = vec4(y + 1.5748 * uv.y, y - 0.1873 * uv.x - 0.4681 * uv.y, y + 1.8556 * uv.x, 1.0);
}`;

/** In the order of their units. */
const TEXTURES = [
  "luma",
  "blue",
  "red",
  "places",
  "blueDiagonal",
  "redDiagonal",
  "original",
  "blocks",
] as const;
type Name = (typeof TEXTURES)[number];

export interface Painter {
  /** Whether there is a color for each pixel. */
  readonly hasDetails: boolean;

  /** Whether the next `setVideo` needs to know what is in the picture, which `state` is about. If not,
   * it still wants to know once nothing moves. */
  needsPlanes(state: Uint8Array): boolean;

  setVideo(video: Decoded, planes: Planes | undefined): void;

  /** None if there is only one video. */
  setDetails(planes: Planes | undefined): void;

  /** `state` says for each block what the shader's `blocks` does. */
  setBlocks(state: Uint8Array, across: number): void;

  /** `strip` has some of a row of blocks, side by side. `places` says where they start and end. If not
   * `isNew`, they have looked almost the same for a while. */
  setOriginal(
    strip: ImageData,
    row: number,
    places: (readonly [number, number])[],
    size: [number, number],
    isNew: boolean,
  ): void;

  /** `isStill` if nothing new has come for a while. */
  draw(width: number, height: number, isStill?: boolean): void;

  /** The video below the canvas shows the picture with this time now. */
  belowIsShown?(time: number): void;

  /** Whether the canvas has had nothing for a while, because that video shows everything. */
  readonly isEmpty?: boolean;
}

/** Names of what does the GPU's work on the CPU. With it, drawing takes longer than without
 * WebGL, and not every browser says so by itself. */
const EMULATED = /swiftshader|llvmpipe|softpipe|software|basic render/i;

/** `below` leads to a video element with the same size and place, if the browser can do that. */
export function createPainter(canvas: OffscreenCanvas, below?: WritableStream<VideoFrame>): Painter {
  // A canvas that has been asked for one kind of drawing can't do the other.
  if (hasGpu(new OffscreenCanvas(1, 1))) {
    const gl = canvas.getContext("webgl2", { alpha: false, antialias: false, depth: false });
    if (gl) {
      return new GpuPainter(gl);
    }
  }
  return new PlainPainter(canvas, below);
}

function hasGpu(canvas: OffscreenCanvas): boolean {
  const gl = canvas.getContext("webgl2", { failIfMajorPerformanceCaveat: true });
  if (!gl) {
    return false;
  }
  const names = gl.getExtension("WEBGL_debug_renderer_info");
  const name = String(gl.getParameter(names ? names.UNMASKED_RENDERER_WEBGL : gl.RENDERER));
  gl.getExtension("WEBGL_lose_context")?.loseContext();
  return !EMULATED.test(name);
}

class GpuPainter implements Painter {
  #gl: WebGL2RenderingContext;
  #program: WebGLProgram;
  #textures = new Map<Name, WebGLTexture>();
  #places = new Map<string, WebGLUniformLocation | null>();
  /** The size and kind that each texture has. */
  #shapes = new Map<Name, string>();
  #hasDetails = false;
  #isFull = false;
  #isShared: [boolean, boolean] = [false, false];

  constructor(gl: WebGL2RenderingContext) {
    this.#gl = gl;
    this.#program = this.#link();
    gl.useProgram(this.#program);
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
    TEXTURES.forEach((name, unit) => gl.uniform1i(this.#place(name), unit));
  }

  get hasDetails(): boolean {
    return this.#hasDetails || this.#isFull;
  }

  needsPlanes(): boolean {
    return true;
  }

  setVideo(_video: Decoded, planes: Planes): void {
    this.#isShared[0] = this.#setPlanes(["luma", "blue", "red"], planes);
    this.#isFull = planes.isFull;
  }

  setDetails(planes: Planes | undefined): void {
    this.#hasDetails = planes !== undefined;
    if (planes) {
      this.#isShared[1] = this.#setPlanes(["places", "blueDiagonal", "redDiagonal"], planes);
    }
  }

  setBlocks(state: Uint8Array, across: number): void {
    const gl = this.#gl;
    this.#use("blocks", gl.R8UI, across, state.length / across);
    gl.texSubImage2D(
      gl.TEXTURE_2D, 0, 0, 0, across, state.length / across,
      gl.RED_INTEGER, gl.UNSIGNED_BYTE, state,
    );
  }

  setOriginal(
    strip: ImageData,
    row: number,
    places: (readonly [number, number])[],
    [width, height]: [number, number],
  ): void {
    const gl = this.#gl;
    this.#use("original", gl.RGBA8, width, height);
    gl.pixelStorei(gl.UNPACK_ROW_LENGTH, strip.width);
    const pixels = new Uint8Array(strip.data.buffer, strip.data.byteOffset, strip.data.length);
    let skipped = 0;
    for (const [left, right] of places) {
      gl.pixelStorei(gl.UNPACK_SKIP_PIXELS, skipped);
      gl.texSubImage2D(
        gl.TEXTURE_2D, 0, left, row * SIDE, right - left, strip.height,
        gl.RGBA, gl.UNSIGNED_BYTE, pixels,
      );
      skipped += right - left;
    }
    gl.pixelStorei(gl.UNPACK_SKIP_PIXELS, 0);
    gl.pixelStorei(gl.UNPACK_ROW_LENGTH, 0);
  }

  draw(width: number, height: number): void {
    const gl = this.#gl;
    if (gl.canvas.width !== width || gl.canvas.height !== height) {
      gl.canvas.width = width;
      gl.canvas.height = height;
    }
    gl.viewport(0, 0, width, height);
    gl.uniform2i(this.#place("size"), width, height);
    gl.uniform1i(this.#place("hasDetails"), Number(this.#hasDetails));
    gl.uniform1i(this.#place("isFull"), Number(this.#isFull));
    gl.uniform2i(this.#place("isShared"), Number(this.#isShared[0]), Number(this.#isShared[1]));
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  }

  /** Returns whether U and V share a texture. */
  #setPlanes(names: [Name, Name, Name], { width, height, isFull, data, layout }: Planes): boolean {
    const gl = this.#gl;
    const isShared = layout.length === 2;
    layout.forEach(({ offset, stride }, i) => {
      const half = i > 0 && !isFull ? 2 : 1;
      const [columns, rows] = [Math.ceil(width / half), Math.ceil(height / half)];
      const both = isShared && i > 0;
      const bytes = both ? 2 : 1;
      const upload = (name: Name) => {
        this.#use(name, both ? gl.RG8 : gl.R8, columns, rows);
        gl.pixelStorei(gl.UNPACK_ROW_LENGTH, stride / bytes);
        gl.texSubImage2D(
          gl.TEXTURE_2D, 0, 0, 0, columns, rows,
          both ? gl.RG : gl.RED, gl.UNSIGNED_BYTE, data, offset,
        );
        gl.pixelStorei(gl.UNPACK_ROW_LENGTH, 0);
      };
      upload(names[i]!);
      if (both) {
        gl.activeTexture(gl.TEXTURE0 + TEXTURES.indexOf(names[2]));
        gl.bindTexture(gl.TEXTURE_2D, this.#textures.get(names[1])!);
      }
    });
    return isShared;
  }

  /** Makes this texture the one that changes, with this size. */
  #use(name: Name, kind: number, width: number, height: number): void {
    const gl = this.#gl;
    gl.activeTexture(gl.TEXTURE0 + TEXTURES.indexOf(name));
    gl.bindTexture(gl.TEXTURE_2D, this.#textures.get(name) ?? null);
    const shape = [kind, width, height].join();
    if (this.#shapes.get(name) === shape) {
      return;
    }
    // One with a fixed size can't get another.
    const texture = gl.createTexture();
    gl.deleteTexture(this.#textures.get(name) ?? null);
    this.#textures.set(name, texture);
    gl.bindTexture(gl.TEXTURE_2D, texture);
    for (const side of [gl.TEXTURE_MIN_FILTER, gl.TEXTURE_MAG_FILTER]) {
      gl.texParameteri(gl.TEXTURE_2D, side, gl.NEAREST);
    }
    gl.texStorage2D(gl.TEXTURE_2D, 1, kind, width, height);
    this.#shapes.set(name, shape);
  }

  #place(name: string): WebGLUniformLocation | null {
    let place = this.#places.get(name);
    if (place === undefined) {
      place = this.#gl.getUniformLocation(this.#program, name);
      this.#places.set(name, place);
    }
    return place;
  }

  #link(): WebGLProgram {
    const gl = this.#gl;
    const program = gl.createProgram();
    for (const [kind, code] of [[gl.VERTEX_SHADER, CORNER], [gl.FRAGMENT_SHADER, COLOR]] as const) {
      const shader = gl.createShader(kind)!;
      gl.shaderSource(shader, code);
      gl.compileShader(shader);
      gl.attachShader(program, shader);
      gl.deleteShader(shader);
      const problem = gl.getShaderInfoLog(shader);
      if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
        throw new Error(`Can't draw: ${problem}`);
      }
    }
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
      throw new Error(`Can't draw: ${gl.getProgramInfoLog(program)}`);
    }
    return program;
  }
}
