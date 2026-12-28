import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";
import { zstdCompressSync } from "node:zlib";
import { Strips } from "../src/strips.ts";

test("original pixels come back exactly", async () => {
  const strips = await Strips.load(await readFile("../built/strips.wasm"));
  // Two lines with two pixels. Planes of what blue, green and red add to the pixel on the left.
  const blue = [10, 5, 0, 255];
  const green = [20 - 10, 0 - 5, 0, 1 - 255];
  const red = [20 - 30, 0 - 1, 0, 1 - 2];
  const packed = zstdCompressSync(new Uint8Array([blue, green, red].flat()));
  const expected = [30, 20, 10, 255, 31, 20, 15, 255, 0, 0, 0, 255, 2, 1, 255, 255];
  // Both are used again.
  for (let i = 0; i < 2; i++) {
    assert.deepEqual([...strips.unpack(packed, 2, 2)], expected);
    assert.throws(() => strips.unpack(packed, 2, 3));
    assert.throws(() => strips.unpack(packed.subarray(1), 2, 2));
  }
});
